//! The project this server was started in: its configuration, its kinds, and
//! the read model the indexer left behind.
//!
//! Nothing here is re-read per request. A server that reloaded kite.yaml on
//! every call would answer two callers from two different projects during a
//! save, and the Go side does not do that either.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kite_site::config;
use kite_site::types;

use crate::theme;
use crate::url::Resolver;

/// Where the derived index lives, relative to the project root. The Go side's
/// `index.Path`, and the one path both implementations agree on.
pub const INDEX_PATH: &str = ".kite/cache/index.db";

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
    /// The theme the site names, as its `theme.yaml` describes it. Read once,
    /// with the config: the studio asks it for the layouts a kind may choose,
    /// and the identity of a server does not change under a request.
    pub theme: theme::Manifest,
}

impl Project {
    /// Reads the project rooted at `root`.
    pub fn open(root: &Path) -> anyhow::Result<Arc<Self>> {
        let config = config::load(root)
            .map_err(|err| anyhow::anyhow!("{err}"))
            .map_err(|err| err.context(format!("read the project in {}", root.display())))?;
        let kinds = types::kinds(&config);
        let resolver = Resolver::new(&config, &kinds);
        let theme =
            theme::open(root, &config.theme.name).map_err(|err| anyhow::anyhow!("{err}"))?;
        Ok(Arc::new(Self {
            root: root.to_path_buf(),
            config,
            kinds,
            resolver,
            theme,
        }))
    }

    /// The index file, whether or not it exists yet.
    pub fn index_path(&self) -> PathBuf {
        self.root.join(INDEX_PATH)
    }
}
