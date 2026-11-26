//! The project this server was started in: its configuration, its kinds, and
//! the read model the indexer left behind.
//!
//! The project is read twice over: once to answer a request, and again when the
//! files it was read from have changed. A site is edited while it is served --
//! that is the studio's whole point -- so a server that only ever read kite.yaml
//! at startup would keep answering from a project its author already changed,
//! and a save would be checked against a revision nobody can see any more.
//!
//! Re-reading is not done per request: two files are compared with the bytes
//! they had when the answer was read, and only a difference costs a reload.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use kite_site::config;
use kite_site::types;
use sha2::{Digest, Sha256};

use crate::theme;
use crate::url::Resolver;

/// Where the derived index lives, relative to the project root. The Go side's
/// `index.Path`, and the one path both implementations agree on.
pub const INDEX_PATH: &str = ".kite/cache/index.db";

/// The root of the project `dir` is inside of, if there is one.
///
/// The same walk as [find_root], and separated from it because "there is no
/// project here" is two different things to two callers: an error a command
/// stops on, or the answer that says a folder is still empty. A caller that
/// can act on the absence should have it as a value rather than reading an
/// error message to find out which kind of failure it is holding.
pub fn search(dir: &Path) -> anyhow::Result<Option<PathBuf>> {
    // Made absolute the way Go's `filepath.Abs` does it: no symlink is resolved,
    // so the root a build reports is the path the author typed.
    let abs = std::path::absolute(dir)?;
    Ok(abs
        .ancestors()
        .find(|at| at.join(config::NAME).is_file())
        .map(Path::to_path_buf))
}

/// The root of the project `dir` is inside of, found by walking up until a
/// `kite.yaml` turns up.
///
/// One project is one tree: the content, the theme and the output directory are
/// all named from its root, so a command run three levels down writes the same
/// site a command run at the top does. Without the walk, that command would
/// describe no project at all.
pub fn find_root(dir: &Path) -> anyhow::Result<PathBuf> {
    match search(dir)? {
        Some(root) => Ok(root),
        None => anyhow::bail!(
            "project: no {} found in this directory or any parent",
            config::NAME
        ),
    }
}

/// The root a command should work in: the project this directory is inside
/// of, or the one error a person reading it can act on.
///
/// The advice is part of the message because a command run in the wrong folder
/// is the most common way to arrive here, and `kite init` is the answer to
/// every one of those.
pub fn open_root() -> anyhow::Result<PathBuf> {
    match find_root(&std::env::current_dir()?) {
        Ok(root) => Ok(root),
        Err(err) => anyhow::bail!("{err:#}\n\nrun 'kite init' to create one"),
    }
}

/// A project as this binary sees it.
pub struct Project {
    pub root: PathBuf,
    /// The configuration as read and normalized, which is what every answer
    /// about the project's own identity comes from (its title, its store, the
    /// theme it names).
    pub config: config::Config,
    /// The kinds the site declares, in the order `content.types` lists them.
    /// `/site` counts each one, so the order here is the order of that answer.
    pub kinds: Vec<types::Kind>,
    pub resolver: Resolver,
    /// The theme the site names, as its `theme.yaml` describes it. Read with the
    /// config: the studio asks it for the layouts a kind may choose and for the
    /// settings form it declares, and both are read from the same file.
    pub theme: theme::Manifest,
    /// The configuration file's own bytes, hashed: what a client sends back as
    /// `If-Match` so that a save cannot overwrite an edit it never saw.
    pub revision: String,
}

impl Project {
    /// Reads the project rooted at `root`.
    pub fn open(root: &Path) -> anyhow::Result<Arc<Self>> {
        let config = config::load(root)
            .map_err(|err| anyhow::anyhow!("{err}"))
            .map_err(|err| err.context(format!("read the project in {}", root.display())))?;
        let kinds =
            types::kinds(&config).map_err(|err| anyhow::anyhow!("config: content.types: {err}"))?;
        let resolver = Resolver::new(&config, &kinds);
        let theme =
            theme::open(root, &config.theme.name).map_err(|err| anyhow::anyhow!("{err}"))?;
        let revision = revision_of(&root.join(config::NAME));
        Ok(Arc::new(Self {
            root: root.to_path_buf(),
            config,
            kinds,
            resolver,
            theme,
            revision,
        }))
    }
}

/// The revision of the configuration file: `sha256:` and the digest of its
/// bytes, which is what the Go side reads a stale save against.
///
/// A file that cannot be read hashes as nothing rather than failing the open:
/// a revision is only ever compared with another one.
fn revision_of(path: &Path) -> String {
    match digest_of(path) {
        Some(digest) => format!("sha256:{digest}"),
        None => "sha256:".to_owned(),
    }
}

/// The digest of a file's bytes, or nothing when it cannot be read.
fn digest_of(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|bytes| format!("{:x}", Sha256::digest(&bytes)))
}

/// The revision of some bytes a caller already holds, in the shape a file's
/// revision has: what a save compares its `If-Match` against.
pub fn revision_of_bytes(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

/// A project, and the files it was read from as they stood at the time.
///
/// The digest is of the bytes rather than of the file's timestamp: a save that
/// lands within the same clock tick as the read before it is still a save, and a
/// timestamp that only sometimes notices would answer a form with a revision it
/// has already replaced.
type Seen = Vec<(PathBuf, Option<String>)>;

/// The project as it currently stands, and the last disk state that would not
/// open.
struct Loaded {
    project: Arc<Project>,
    seen: Seen,
    /// The state a re-read was already refused from. Kept so that a file left
    /// half-written reports its problem once instead of on every request; the
    /// project that did open keeps answering meanwhile, as on the Go side.
    refused: Option<Seen>,
}

/// A project that follows its files.
///
/// One lock guards the answer and one guards re-reading it: requests take the
/// first for as long as it takes to clone an `Arc`, so a reload never stands
/// between a request and the project it is answered from.
pub struct Live {
    root: PathBuf,
    loaded: RwLock<Loaded>,
    /// Held for the whole of a re-read, so that a burst of requests after a save
    /// parses the file once rather than once per request.
    reading: tokio::sync::Mutex<()>,
}

impl Live {
    /// The project's root folder, which is where everything stored beside the
    /// project lives: `.kite/secrets` beside the derived index.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Reads the project rooted at `root`.
    pub fn open(root: &Path) -> anyhow::Result<Self> {
        let project = Project::open(root)?;
        let seen = stamps(root, &project);
        Ok(Self {
            root: root.to_path_buf(),
            loaded: RwLock::new(Loaded {
                project,
                seen,
                refused: None,
            }),
            reading: tokio::sync::Mutex::new(()),
        })
    }

    /// The project as the disk holds it now.
    pub async fn project(&self) -> Arc<Project> {
        if self.settled() {
            return self.current();
        }
        let _one_at_a_time = self.reading.lock().await;
        // Another request may have re-read it while this one waited for the
        // lock, which is the ordinary case after a save.
        if self.settled() {
            return self.current();
        }
        self.reread();
        self.current()
    }

    fn current(&self) -> Arc<Project> {
        self.loaded().project.clone()
    }

    fn loaded(&self) -> std::sync::RwLockReadGuard<'_, Loaded> {
        // A lock held only to clone an `Arc` cannot observe a panic in another
        // thread: there is no state a panic could leave inconsistent.
        self.loaded.read().expect("the project lock")
    }

    /// Whether the project in hand is the one on disk, a state it has already
    /// been refused from, or neither.
    fn settled(&self) -> bool {
        let loaded = self.loaded();
        let now = stamps(&self.root, &loaded.project);
        now == loaded.seen || loaded.refused.as_ref() == Some(&now)
    }

    fn reread(&self) {
        match Project::open(&self.root) {
            Ok(project) => {
                let seen = stamps(&self.root, &project);
                *self.loaded.write().expect("the project lock") = Loaded {
                    project,
                    seen,
                    refused: None,
                };
            }
            Err(err) => {
                let mut loaded = self.loaded.write().expect("the project lock");
                loaded.refused = Some(stamps(&self.root, &loaded.project));
                // Said out loud once per distinct state of the file: a project
                // that will not open is something the person editing it has to
                // know about, and a reload that failed silently would leave the
                // symptom to be guessed at.
                eprintln!("kite: the project could not be re-read, so it stays as it was: {err}");
            }
        }
    }
}

/// The files an answer about the project is drawn from, and their digests.
fn stamps(root: &Path, project: &Project) -> Seen {
    let mut files = vec![root.join(config::NAME)];
    if let Some(manifest) = theme::manifest_path(root, &project.theme.name) {
        files.push(manifest);
    }
    files
        .into_iter()
        .map(|path| {
            let digest = digest_of(&path);
            (path, digest)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project directory of this test's own, emptied first: two tests sharing
    /// one would read each other's kite.yaml.
    fn project_dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kite-live-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(config::NAME), "site:\n  title: First\n").unwrap();
        root
    }

    fn write_config(root: &Path, text: &str) {
        std::fs::write(root.join(config::NAME), text).unwrap();
    }

    #[tokio::test]
    async fn a_project_is_read_again_when_its_configuration_changes() {
        let root = project_dir("changed");
        let live = Live::open(&root).expect("the project opens");
        let first = live.project().await;
        assert_eq!(first.config.site.title, "First");

        // A save from the studio, or an editor beside it.
        write_config(&root, "site:\n  title: Second\n");
        let second = live.project().await;
        assert_eq!(second.config.site.title, "Second");
        assert_ne!(
            second.revision, first.revision,
            "the revision a form saves against has to move with the file"
        );

        // A request that finds nothing changed is answered from the project
        // already in hand rather than from a fresh parse.
        assert!(Arc::ptr_eq(&second, &live.project().await));
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn a_theme_that_changes_is_read_again_too() {
        let root = project_dir("theme");
        write_config(&root, "site:\n  title: First\ntheme:\n  name: paper\n");
        let dir = root.join(theme::DIR).join("paper");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join(theme::MANIFEST);
        std::fs::write(&manifest, "name: paper\ntitle: Paper\n").unwrap();

        let live = Live::open(&root).expect("the project opens");
        assert_eq!(live.project().await.theme.title, "Paper");

        std::fs::write(&manifest, "name: paper\ntitle: Paper, revised\n").unwrap();
        assert_eq!(live.project().await.theme.title, "Paper, revised");
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn a_project_that_will_not_open_keeps_answering_as_it_was() {
        let root = project_dir("broken");
        let live = Live::open(&root).expect("the project opens");
        let before = live.project().await;

        // A file caught halfway through being written is not a project yet.
        write_config(&root, "site: [this is not a mapping\n");
        let after = live.project().await;
        assert_eq!(
            after.config.site.title, "First",
            "the site it last read keeps being served, as on the Go side"
        );
        assert!(Arc::ptr_eq(&before, &after));

        // And once the file makes sense again, the project follows it.
        write_config(&root, "site:\n  title: Third\n");
        assert_eq!(live.project().await.config.site.title, "Third");
        std::fs::remove_dir_all(&root).ok();
    }
}
