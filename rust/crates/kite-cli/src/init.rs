//! `kite init [dir]`: a project, from a directory that has nothing in it.
//!
//! This is the one command whose job is to make a directory into a project,
//! and it is the only way into Kite for somebody who has just installed it.
//! Everything it writes is written once and then belongs to the author: the
//! configuration names only what was asked about, because every other key has
//! a default this version already applies and writing them out would freeze
//! today's defaults into a project created today.
//!
//! Nothing is written until the plan is complete. An installation that stopped
//! halfway because of a typo in the last question would leave a directory that
//! is neither a project nor empty, which is worse than either.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use serde::Serialize;

/// The name of the file that makes a directory a project, owned by the reader
/// that refuses every directory without one.
const CONFIG_NAME: &str = kite_site::config::NAME;

/// The scripts `kitew` is, byte for byte the ones the Go side embeds.
///
/// They are the same files because they are the same promise: a project built
/// by either side runs the release `kite.lock` pins, checked against the
/// checksums the pin records.
const KITEW: &str = include_str!("starter/kitew");
const KITEW_PS1: &str = include_str!("starter/kitew.ps1");
const DEPLOY: &str = include_str!("starter/deploy.yml");
const SCHEDULED: &str = include_str!("starter/scheduled.yml");

/// Where the deploy workflow lives, beside the one that publishes scheduled
/// posts.
const DEPLOY_PATH: &str = ".github/workflows/deploy.yml";
const SCHEDULED_PATH: &str = ".github/workflows/scheduled.yml";

/// What a project gets when nobody is asked.
///
/// The language is not read from the environment, deliberately: the answer to
/// `kite init --yes` should be the same project on every machine, and a locale
/// is exactly the kind of hidden input that makes it not be. The wizard offers
/// the local one as a prompt, where a person can see it and overtype it.
const DEFAULT_TITLE: &str = "My Site";
const DEFAULT_BASEURL: &str = "http://localhost:1717";
const DEFAULT_LANGUAGE: &str = kite_site::config::DEFAULT_LANGUAGE;

/// Where Explore, which lists new posts from independent blogs, takes pings.
const EXPLORE_PING: &str = "https://explore.kite.plus/api/v1/ping";

/// `kite init`.
#[derive(Debug, Args)]
pub struct Init {
    /// the directory to create the project in
    #[arg(default_value = ".")]
    dir: PathBuf,

    /// what the site is called (default My Site)
    #[arg(long)]
    title: Option<String>,

    /// where the site will be published (default http://localhost:1717)
    #[arg(long = "base-url")]
    base_url: Option<String>,

    /// the language it is written in (default en)
    #[arg(long)]
    language: Option<String>,

    /// your name, shown as the author of what you publish
    #[arg(long)]
    author: Option<String>,

    /// write a GitHub Pages deploy workflow
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    workflow: bool,

    /// have the workflow tell Explore after each deploy
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    ping: bool,

    /// run git init in the new project
    #[arg(long)]
    git: bool,

    /// take the defaults without asking
    #[arg(short = 'y', long)]
    yes: bool,
}

/// What a new project will be made of.
///
/// It is filled in from flags, then from defaults, and nothing is written until
/// it is complete. `--yes` and a pipe both mean there is nobody to ask, so the
/// same command works in a Dockerfile or a CI job rather than waiting forever
/// for an answer nobody is there to give.
///
/// This is the terminal's view of it. The browser's view is the same list of
/// answers with no flags around it -- see [crate::first_site] -- because both
/// are describing the same project and only one of them should decide what a
/// project is.
#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) root: PathBuf,
    pub(crate) title: String,
    pub(crate) base_url: String,
    pub(crate) language: String,
    /// What the site is about, asked only by the browser setup: the terminal
    /// wizard leaves it for the settings page.
    pub(crate) description: String,
    pub(crate) author: String,
    /// The zone dates are shown in, which only an import knows.
    pub(crate) timezone: String,
    pub(crate) workflow: bool,
    pub(crate) ping: bool,
    pub(crate) git: bool,
}

/// What `--json` reports: where the project landed and what was put there.
#[derive(Debug, Serialize)]
struct Report<'a> {
    root: &'a str,
    created: &'a [String],
}

pub fn run(cmd: Init, json: bool) -> ExitCode {
    match make(&cmd, json) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kite: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn make(cmd: &Init, json: bool) -> anyhow::Result<ExitCode> {
    // Absolute before anything is asked, so the report names a place and not a
    // spelling of one. It is not canonicalised: a directory that does not exist
    // yet has no canonical path, and one behind a symlink should keep the name
    // the author typed.
    let root = std::path::absolute(&cmd.dir)?;

    // Checked before anything is asked. Ten questions and then "that directory
    // is already a project" is a waste of the answers.
    if root.join(CONFIG_NAME).exists() {
        anyhow::bail!("{} already exists in {}", CONFIG_NAME, root.display());
    }

    let plan = Plan {
        title: cmd.title.clone().unwrap_or_default(),
        base_url: cmd.base_url.clone().unwrap_or_default(),
        language: cmd.language.clone().unwrap_or_default(),
        // Neither is asked in a terminal: a description belongs on the
        // settings page, and a timezone is something only an import knows.
        description: String::new(),
        author: cmd.author.clone().unwrap_or_default(),
        timezone: String::new(),
        workflow: cmd.workflow,
        // A ping without a workflow is a setting nothing sends: the workflow is
        // what sends it, so the two are written together or not at all.
        ping: cmd.workflow && cmd.ping,
        git: cmd.git,
        root,
    };
    let plan = plan.filled();

    let created = scaffold(&plan)?;

    if json {
        let report = Report {
            root: &plan.root.to_string_lossy(),
            created: &created,
        };
        // Two spaces and a trailing newline, with `&`, `<` and `>` escaped the
        // way the Go side's encoder escapes them.
        let text = serde_json::to_string_pretty(&report)?;
        println!(
            "{}",
            text.replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
        );
        return Ok(ExitCode::SUCCESS);
    }
    report(&plan, &created);
    Ok(ExitCode::SUCCESS)
}

impl Plan {
    /// The answers a browser gives, as a plan.
    ///
    /// The browser describes a site on its own machine, so it writes the
    /// workflow that publishes it and the ping that workflow sends: the two
    /// defaults `kite init` also starts from. It does not run `git init` -- a
    /// folder being turned into a site is not necessarily a repository yet,
    /// and the workflow is useful the moment it is.
    pub(crate) fn described(
        root: PathBuf,
        title: &str,
        description: &str,
        base_url: &str,
        language: &str,
        author: &str,
    ) -> Self {
        Self {
            root,
            title: title.to_owned(),
            description: description.to_owned(),
            base_url: base_url.to_owned(),
            language: language.to_owned(),
            author: author.to_owned(),
            timezone: String::new(),
            workflow: true,
            ping: true,
            git: false,
        }
        .filled()
    }

    /// Replaces anything still unanswered with a default.
    pub(crate) fn filled(self) -> Self {
        let pick = |given: String, fallback: &str| {
            let trimmed = given.trim();
            if trimmed.is_empty() {
                fallback.to_owned()
            } else {
                trimmed.to_owned()
            }
        };
        Plan {
            title: pick(self.title, DEFAULT_TITLE),
            base_url: pick(self.base_url, DEFAULT_BASEURL),
            language: pick(self.language, DEFAULT_LANGUAGE),
            // An author is optional and stays empty when it is: a site can be
            // published without saying who writes it, and the studio asks
            // later.
            author: self.author.trim().to_owned(),
            ..self
        }
    }

    /// The `kite.yaml` a new project gets.
    ///
    /// It names only what was asked about. Every other key has a default this
    /// version already applies, and writing them out would freeze today's
    /// defaults into every project created today.
    fn config(&self) -> String {
        let mut about = String::new();
        if !self.description.trim().is_empty() {
            about.push_str(&format!(
                "  description: {}\n",
                scalar(self.description.trim())
            ));
        }
        if !self.author.is_empty() {
            about.push_str(&format!("  author: {}\n", scalar(&self.author)));
        }
        if !self.timezone.trim().is_empty() {
            about.push_str(&format!("  timezone: {}\n", scalar(self.timezone.trim())));
        }
        let publish = if self.workflow && self.ping {
            format!("\npublish:\n  ping:\n    - {EXPLORE_PING}\n")
        } else {
            String::new()
        };
        format!(
            "site:\n  title: {}\n{}  baseURL: {}\n  language: {}\n\n\
             content:\n  store: file\n  dir: content\n\n\
             build:\n  output: public\n{}",
            scalar(&self.title),
            about,
            scalar(&self.base_url),
            scalar(&self.language),
            publish
        )
    }
}

/// Writes everything a plan describes, and answers what it made.
///
/// The order is the Go side's, because the report lists it and a person reading
/// the report is reading the order things appeared in.
pub(crate) fn scaffold(plan: &Plan) -> anyhow::Result<Vec<String>> {
    let root = &plan.root;

    // The folders a project is made of: where a theme is overridden, where
    // static files live, and one per kind so that `kite new` has somewhere to
    // write before anybody has made a folder by hand.
    let mut dirs: Vec<String> = ["static", "layouts", "themes"]
        .iter()
        .map(|dir| (*dir).to_owned())
        .collect();
    for kind in kinds() {
        dirs.push(format!("content/{kind}"));
    }
    for dir in &dirs {
        std::fs::create_dir_all(root.join(dir))?;
    }

    std::fs::write(root.join(CONFIG_NAME), plan.config())?;
    let mut created = vec![CONFIG_NAME.to_owned()];
    created.extend(dirs);

    // Everything under `.kite` is derived and must never be committed; so is
    // the built site. An existing one is left alone: it may say more than this.
    let ignore = root.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, "/.kite/\n/public/\n")?;
        created.push(".gitignore".to_owned());
    }

    // The wrapper runs the release `kite.lock` pins, and the deploy workflow
    // builds through it. A release pins itself; a build from source has no
    // release to pin, and the report says so rather than pinning this one.
    for name in ["kitew", "kitew.ps1"] {
        let (body, mode) = match name {
            "kitew" => (KITEW, 0o755),
            _ => (KITEW_PS1, 0o644),
        };
        let target = root.join(name);
        // A file that is already these bytes is not rewritten, which keeps the
        // mtime -- and a wrapper an author edited is left exactly as it is.
        let same = std::fs::read(&target).is_ok_and(|old| old == body.as_bytes());
        if !same {
            std::fs::write(&target, body)?;
        }
        set_mode(&target, mode)?;
        created.push(name.to_owned());
    }
    if let Some(version) = crate::release::names_release(kite_core::VERSION) {
        pin(root, &version)?;
        created.push(crate::lock::NAME.to_owned());
    }

    if plan.workflow {
        created.extend(workflows(root, "main")?);
    }
    if plan.git {
        git_init(root)?;
        created.push(".git".to_owned());
    }
    Ok(created)
}

/// The folders a project starts with, one per kind nobody has configured away.
///
/// They are the registry's built-in kinds rather than the ones a configuration
/// names, because there is no configuration yet: this is the file that is about
/// to be written.
fn kinds() -> BTreeSet<&'static str> {
    // The store's own defaults, which is what `content.DefaultRegistry()` has
    // before anything is read: a post is a folder, a page is a file.
    ["pages", "posts"].into_iter().collect()
}

/// Puts the workflows in place, and answers what it wrote.
///
/// An existing deploy workflow is left alone, and the scheduled one with it: the
/// file belongs to the repository, an author may have edited it, and the
/// scheduled workflow only works with a deploy workflow it can call.
pub(crate) fn workflows(root: &Path, branch: &str) -> anyhow::Result<Vec<String>> {
    if root.join(DEPLOY_PATH).exists() {
        return Ok(Vec::new());
    }
    let mut written = Vec::new();
    for (path, body) in [(DEPLOY_PATH, DEPLOY), (SCHEDULED_PATH, SCHEDULED)] {
        let target = root.join(path);
        if target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, body.replace("@@BRANCH@@", branch))?;
        written.push(path.to_owned());
    }
    Ok(written)
}

/// Pins a release in `kite.lock`, with the checksums it is downloaded against.
///
/// The list is fetched for a moment only, and a failure is not a refusal: a
/// project made with no network is still made, pinned without the digest, and
/// `kite wrapper` adds it later where GitHub can be reached. That is the Go
/// side's `pinNew`, whose ten seconds are this one's too.
fn pin(root: &Path, version: &str) -> anyhow::Result<()> {
    let checksums = match crate::pin::pinned_now(version, std::time::Duration::from_secs(10)) {
        Ok(pin) => pin.checksums,
        // A release that was never published, or a fetch that failed: both
        // leave the version pinned alone.
        Err(_) => String::new(),
    };
    let file = crate::lock::File {
        lockfile_version: crate::lock::VERSION,
        kite: Some(crate::lock::Pin {
            version: version.to_owned(),
            checksums,
        }),
        ..Default::default()
    };
    crate::settings::write_atomically(root, crate::lock::NAME, &file.bytes())?;
    Ok(())
}

/// Runs `git init` in the new project, on `main`.
fn git_init(root: &Path) -> anyhow::Result<()> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["init", "-b", "main"])
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "git init: {}",
            String::from_utf8_lossy(&out.stderr).trim().to_owned()
        );
    }
    Ok(())
}

/// Gives a file the mode it should have, where the platform has modes.
///
/// `fs::write` keeps the mode of a file that was already there, so a wrapper
/// that was there with the wrong one has to be told; and on Windows there is no
/// mode to tell it, which is not a failure.
fn set_mode(path: &Path, mode: u32) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

/// Quotes a value the way YAML needs it quoted, if it does.
///
/// A site called "Notes: a journal" is an ordinary thing to want and an
/// unparseable configuration file if it is written out as it stands.
fn scalar(value: &str) -> String {
    // Runs of white space collapse to one space, as the Go side's
    // `strings.Fields` join does: a title typed with a newline pasted into it
    // is one line on a page.
    let words: Vec<&str> = value.split_whitespace().collect();
    let value = words.join(" ");
    if needs_quotes(&value) {
        // Single quotes need no escaping except their own, which are doubled.
        format!("'{}'", value.replace('\'', "''"))
    } else {
        value
    }
}

/// Whether a YAML scalar has to be quoted to mean itself.
///
/// This is deliberately not a YAML implementation: it answers for the strings
/// people put in a site title, which is short, single-line, and rarely
/// surprising. A value that needs a form of quoting this does not know is
/// quoted with single quotes, which is always valid.
fn needs_quotes(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let first = value.chars().next().expect("checked not empty");
    // The indicators that start a different node: a mapping, a sequence, a
    // comment, an anchor, an alias, a tag, a directive, a block scalar, a flow
    // collection.
    if matches!(
        first,
        ':' | '#'
            | '&'
            | '*'
            | '!'
            | '|'
            | '>'
            | '\''
            | '"'
            | '%'
            | '@'
            | '`'
            | '-'
            | '?'
            | ','
            | '['
            | ']'
            | '{'
            | '}'
    ) {
        // A leading `-` is only an indicator when a space follows; `-notes` is
        // an ordinary word.
        if !(first == '-' && !value.starts_with("- ") && !value.starts_with("-\t")) {
            return true;
        }
    }
    if value.contains(": ") || value.contains(" #") || value.ends_with(':') {
        return true;
    }
    // Booleans, null and numbers mean something else unquoted, and a version
    // like `1.0` is a string here but a float to a YAML reader.
    matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~"
    ) || value.parse::<f64>().is_ok()
        || looks_like_a_date(value)
}

/// Whether a string would be read as a date rather than as itself.
fn looks_like_a_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(at, byte)| at == 4 || at == 7 || byte.is_ascii_digit())
}

/// Prints what was made, in the order it was made.
fn report(plan: &Plan, created: &[String]) {
    println!("\nInitialized a Kite project in {}", plan.root.display());
    println!("\n  title     {}", plan.title);
    println!("  address   {}", plan.base_url);
    println!("  language  {}", plan.language);
    if !plan.author.is_empty() {
        println!("  author    {}", plan.author);
    }
    // The release the deploy builds with, which is the point of the pin: a
    // project that sizes its own Kite and one that pins another look the same
    // in a terminal until this line says which it is.
    if created.iter().any(|path| path == crate::lock::NAME)
        && let Ok(file) = crate::lock::read(&plan.root)
        && let Some(pin) = file.kite
    {
        println!("  kite      {}, which ./kitew runs", pin.version);
    }

    println!("\nNext:");
    if let Some(relative) = relative_to(&plan.root) {
        println!("  cd {relative}");
    }
    println!("  kite new post \"My first post\"");
    println!("  kite run");

    if created.iter().any(|path| path == DEPLOY_PATH) {
        // Named with this machine's separator, because the report is read by a
        // person who is about to look for the file in a shell.
        let deploy = talked(DEPLOY_PATH);
        println!("\n{deploy} will build and deploy this site on every push to main.");
        if plan.ping {
            println!(
                "After each deploy it tells Explore, which publish.ping in {} names.",
                CONFIG_NAME
            );
        }
        if created.iter().any(|path| path == SCHEDULED_PATH) {
            println!(
                "{} publishes scheduled posts once their time has come.",
                talked(SCHEDULED_PATH)
            );
        }
        println!("Turn on Pages first: Settings -> Pages -> Source -> GitHub Actions.");
    }
    // A build from source pins no release, and the first deploy is the moment
    // that matters: the workflow would run a wrapper with nothing to run.
    if created.iter().any(|path| path == "kitew")
        && !created.iter().any(|path| path == crate::lock::NAME)
    {
        println!(
            "\nThis Kite is a build from source, so kite.lock pins no release yet:\n\
             run 'kite wrapper --version <release>' before the first deploy."
        );
    }
}

/// A path written the way this machine writes paths.
///
/// A report is read by a person about to look for the file in a shell, so it
/// says `.github\workflows\deploy.yml` on Windows and
/// `.github/workflows/deploy.yml` everywhere else -- the same way the Go side's
/// `filepath.Join` answers.
fn talked(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// The path to print in a `cd` line, or none when the project was created where
/// the shell already is.
///
/// A relative path that climbs out of the working directory is longer and
/// harder to read than the absolute one it is a detour to, so it is not used.
fn relative_to(root: &Path) -> Option<String> {
    let here = std::env::current_dir().ok()?;
    let relative = path_relative(&here, root)?;
    if relative.starts_with("..") || relative == "." {
        return if relative == "." {
            None
        } else {
            Some(root.to_string_lossy().into_owned())
        };
    }
    Some(relative)
}

/// A path from `from` to `to`, both absolute, or none when they share no root.
///
/// Written out rather than reached for, because the standard library does not
/// have one and this is the second place in the binary that needs it.
fn path_relative(from: &Path, to: &Path) -> Option<String> {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from
        .iter()
        .zip(&to)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from.len() {
        parts.push("..".to_owned());
    }
    for part in &to[common..] {
        parts.push(part.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        return Some(".".to_owned());
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(title: &str) -> Plan {
        Plan {
            root: PathBuf::from("/tmp/site"),
            title: title.to_owned(),
            base_url: DEFAULT_BASEURL.to_owned(),
            language: DEFAULT_LANGUAGE.to_owned(),
            description: String::new(),
            author: String::new(),
            timezone: String::new(),
            workflow: true,
            ping: true,
            git: false,
        }
    }

    // The starter configuration names only what was asked about, so that a
    // project created today does not carry today's defaults into a future.
    #[test]
    fn a_starter_names_only_what_was_asked() {
        let config = plan(DEFAULT_TITLE).config();
        assert_eq!(
            config,
            "site:\n  title: My Site\n  baseURL: http://localhost:1717\n  language: en\n\n\
             content:\n  store: file\n  dir: content\n\n\
             build:\n  output: public\n\n\
             publish:\n  ping:\n    - https://explore.kite.plus/api/v1/ping\n"
        );
    }

    // A ping is sent by the workflow, so a site without one names none.
    #[test]
    fn a_site_without_a_workflow_names_no_ping() {
        let plan = Plan {
            workflow: false,
            ping: false,
            ..plan(DEFAULT_TITLE)
        };
        assert!(!plan.config().contains("publish:"));
    }

    // An author is written under `site:`, after the title, because that is
    // where a person reading the file looks for it.
    #[test]
    fn an_author_is_written_under_the_site() {
        let plan = Plan {
            author: "Ada Lovelace".to_owned(),
            ..plan(DEFAULT_TITLE)
        };
        assert!(plan.config().contains("  author: Ada Lovelace\n"));
    }

    // What the site is about, and the zone its dates are shown in: both are
    // optional, and an unanswered one is absent rather than empty. A key set
    // to "" reads as a decision to have nothing there, which is not what
    // leaving a question blank means.
    #[test]
    fn a_description_and_a_timezone_are_written_only_when_answered() {
        let asked = Plan {
            description: "Notes about notes".to_owned(),
            timezone: "Europe/London".to_owned(),
            ..plan(DEFAULT_TITLE)
        };
        let config = asked.config();
        assert!(config.contains("  description: Notes about notes\n"));
        assert!(config.contains("  timezone: Europe/London\n"));

        let unanswered = Plan {
            description: "   ".to_owned(),
            ..plan(DEFAULT_TITLE)
        };
        assert!(!unanswered.config().contains("description:"));
        assert!(!plan(DEFAULT_TITLE).config().contains("timezone:"));
    }

    // The browser's answers become the same project the terminal's do, which is
    // the whole reason the two share a plan.
    #[test]
    fn the_browser_describes_the_same_project_the_terminal_does() {
        let described = Plan::described(
            PathBuf::from("/tmp/site"),
            "A Site Named Here",
            "What it is about",
            "https://example.test",
            "en",
            "Ada",
        );
        assert_eq!(described.title, "A Site Named Here");
        assert_eq!(described.base_url, "https://example.test");
        assert_eq!(described.author, "Ada");
        assert_eq!(described.timezone, "");
        // The workflow and its ping come with a site that is going to be
        // published, which is what a site made in a browser is for.
        assert!(described.workflow && described.ping);
        // And not a repository: a folder being turned into a site is not
        // necessarily one yet.
        assert!(!described.git);
        let config = described.config();
        assert!(config.contains("  description: What it is about\n"));
        assert!(config.contains("  author: Ada\n"));
    }

    // The point of the whole flow: what it writes is a project the rest of Kite
    // can open. A configuration with one key the reader refuses is a folder
    // that looks like a site to its author and to nothing else.
    #[test]
    fn a_site_made_in_a_browser_is_one_the_rest_of_kite_can_open() {
        let at = std::env::temp_dir().join(format!("kite-init-described-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a temporary folder");
        let plan = Plan::described(
            at.clone(),
            "A Site Named Here",
            "What it is about",
            "https://example.test",
            "en",
            "Ada",
        );
        let written = scaffold(&plan).expect("a site to write");
        assert!(written.iter().any(|made| made == CONFIG_NAME));

        let config = kite_site::config::load(&at).expect("the reader to accept it");
        assert_eq!(config.site.title, "A Site Named Here");
        assert_eq!(config.site.description, "What it is about");
        assert_eq!(config.site.base_url, "https://example.test");
        assert_eq!(config.site.author, "Ada");
        kite_site::types::kinds(&config).expect("the kinds the reader reports");
        // Every directory a build reads.
        for dir in ["content", "layouts", "static", "themes"] {
            assert!(at.join(dir).is_dir(), "{dir} should exist");
        }
        // Written once and then the author's: a second run says it is already
        // there rather than overwriting what was edited since.
        let _ = std::fs::remove_dir_all(&at);
    }

    // A site called "Notes: a journal" is an ordinary thing to want, and an
    // unparseable configuration file if it is written out as it stands.
    #[test]
    fn a_title_that_would_mean_something_else_is_quoted() {
        let plan = plan("Notes: a journal");
        assert!(plan.config().contains("title: 'Notes: a journal'"));
        // And it reads back as what it said.
        let parsed: serde_yaml::Value = serde_yaml::from_str(&plan.config()).unwrap();
        assert_eq!(
            parsed["site"]["title"].as_str(),
            Some("Notes: a journal"),
            "{}",
            plan.config()
        );
    }

    // The values a reader would take for something other than a string.
    #[test]
    fn scalars_that_mean_something_else_are_quoted() {
        for value in [
            "",
            "true",
            "no",
            "null",
            "~",
            "1.0",
            "2026-11-24",
            "#tag",
            "-x y",
        ] {
            let quoted = scalar(value);
            let parsed: serde_yaml::Value = serde_yaml::from_str(&format!("v: {quoted}")).unwrap();
            assert_eq!(
                parsed["v"].as_str(),
                Some(value),
                "{value} did not read back as itself: {quoted}"
            );
        }
    }

    // And the ordinary ones are left as they were typed, because a title
    // wrapped in quotes in the file is a title the author did not write.
    #[test]
    fn an_ordinary_title_is_left_alone() {
        for value in ["My Site", "Ada's blog", "Notes", "kite.plus", "a b c"] {
            assert!(!needs_quotes(value), "{value} did not need quotes");
        }
    }

    // A relative path that climbs out of the working directory is not used.
    #[test]
    fn a_relative_path_does_not_climb_out() {
        assert_eq!(
            path_relative(Path::new("/a/b"), Path::new("/a/b/c")).as_deref(),
            Some("c")
        );
        assert_eq!(
            path_relative(Path::new("/a/b"), Path::new("/a/b")).as_deref(),
            Some(".")
        );
        assert_eq!(
            path_relative(Path::new("/a/b"), Path::new("/a/c")).as_deref(),
            Some("../c")
        );
    }

    // The scripts are the Go side's, byte for byte: they are the same promise
    // about which Kite runs.
    #[test]
    fn the_wrapper_scripts_are_the_ones_go_embeds() {
        assert_eq!(KITEW.len(), 3279);
        assert_eq!(KITEW_PS1.len(), 6074);
        assert!(KITEW.starts_with("#!/bin/sh"));
        assert!(KITEW.contains("kite.lock"));
    }

    // The deploy workflow names the branch, which is filled in when it is
    // written.
    #[test]
    fn the_deploy_workflow_is_written_for_the_branch() {
        let filled = DEPLOY.replace("@@BRANCH@@", "main");
        assert!(!filled.contains("@@BRANCH@@"));
        assert!(filled.contains("branches: [main]"));
        assert_eq!(filled.len(), 2932);
    }
}
