//! The plugins a site has installed, what each one is, and what it asks to be
//! configured with.
//!
//! A plugin is listed whether or not this build can run it, with the reason in
//! the same field the Go side puts it in. The list is what the studio draws the
//! "nothing installed" screen from, and a plugin whose directory is there is a
//! plugin the owner has: leaving it out would make the next build's refusal look
//! like a site with nothing in `plugins/`.
//!
//! What is not here: installing, removing, and turning on. Those write, and the
//! write side of a plugin is the part that has to agree with the archive and
//! the lock file, so it is answered in its own turn.

use std::collections::BTreeMap;
use std::path::Path;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use kite_site::schema::Values as _;

use crate::contents::{self, State};
use crate::project::Project;
use crate::wire;
use crate::{api, packs, plugin};

/// One plugin on disk: its descriptor, and why this build cannot run it when it
/// cannot.
///
/// The descriptor is read even for a plugin that does not load, because the
/// version and the name are how a person recognises which directory is at
/// fault.
pub struct Installed {
    pub id: String,
    pub manifest: Option<plugin::Manifest>,
    /// Empty when the plugin loads.
    pub problem: String,
}

impl Installed {
    /// Whether this build can run it.
    pub fn usable(&self) -> bool {
        self.problem.is_empty()
    }
}

/// The plugins in a project's `plugins/`, in the order of their names.
pub fn installed(root: &Path) -> Vec<Installed> {
    plugin::installed(root)
        .into_iter()
        .map(|id| match plugin::open(root, &id) {
            Ok(manifest) => Installed {
                id,
                manifest: Some(manifest),
                problem: String::new(),
            },
            Err(problem) => Installed {
                manifest: plugin::manifest(&root.join(plugin::DIR).join(&id)).ok(),
                id,
                problem,
            },
        })
        .collect()
}

/// `GET /api/v1/plugins`.
pub async fn list(state: &State, headers: &HeaderMap) -> Response {
    let project = state.project().await;
    let language = crate::apps::handlers::language(headers);
    let items: Vec<wire::PluginInfo> = installed(&project.root)
        .iter()
        .map(|one| info(&project, one, &language))
        .collect();
    answer(api::succeed(&wire::List::whole(items)))
}

/// `GET /api/v1/plugins/{id}`: the plugin and the settings form it declares.
pub async fn get(state: &State, id: &str, headers: &HeaderMap) -> Response {
    let project = state.project().await;
    let all = installed(&project.root);
    let Some(one) = all.iter().find(|one| one.id == id) else {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("no plugin of that id is installed: {id}"),
        );
    };
    let language = crate::apps::handlers::language(headers);
    let mut detail = wire::PluginDetail {
        info: info(&project, one, &language),
        schema: Vec::new(),
        values: BTreeMap::new(),
        stored: Vec::new(),
    };
    if let Some(manifest) = &one.manifest
        && one.usable()
    {
        // The form is described in the language the request asks for, and
        // resolved from the descriptor as written: only the labels differ
        // between the two, never the values.
        let localized = manifest.localized(word_pack(&project, one, &language).as_ref());
        detail.schema = localized.settings;
        let nothing = BTreeMap::new();
        let stored = project
            .config
            .plugins
            .settings
            .get(&one.id)
            .unwrap_or(&nothing);
        detail.values = manifest.settings.resolve(stored);
        // A key the site stores that the plugin does not declare is passed
        // through to the values rather than dropped, but it is not one of the
        // settings this site stores: the form has no field for it.
        detail.stored = stored
            .keys()
            .filter(|key| manifest.settings.field(key).is_some())
            .cloned()
            .collect();
    }
    let mut response = match api::succeed(&detail) {
        Ok(response) => response,
        Err(err) => return contents::internal(err.into()),
    };
    // Settings saved from this description go back with this revision.
    match HeaderValue::from_str(&format!("\"{}\"", project.revision)) {
        Ok(etag) => {
            response.headers_mut().insert(header::ETAG, etag);
            response
        }
        Err(err) => contents::internal(err.into()),
    }
}

/// One plugin as the list and the detail describe it.
fn info(project: &Project, one: &Installed, language: &str) -> wire::PluginInfo {
    let mut info = wire::PluginInfo {
        id: one.id.clone(),
        // A plugin is called by its id when it has no name of its own.
        name: one.id.clone(),
        version: String::new(),
        description: String::new(),
        author: None,
        license: String::new(),
        homepage: String::new(),
        requires: String::new(),
        enabled: project.config.plugins.enabled.contains(&one.id),
        injects: false,
        hooks: Vec::new(),
        hosts: Vec::new(),
        problem: one.problem.clone(),
    };
    let manifest = match (&one.manifest, one.usable()) {
        (None, _) => return info,
        (Some(manifest), true) => {
            // The other sites its code loads from are worth saying before it is
            // turned on, so they are read out of the descriptor as written.
            info.hosts = manifest.hosts();
            manifest.localized(word_pack(project, one, language).as_ref())
        }
        (Some(manifest), false) => manifest.clone(),
    };
    if !manifest.name.is_empty() {
        info.name = manifest.name.clone();
    }
    info.version = manifest.version.clone();
    info.description = manifest.description.clone();
    info.license = manifest.license.clone();
    info.homepage = manifest.homepage.clone();
    info.requires = manifest.requires.clone();
    info.injects = !manifest.inject.is_empty();
    info.hooks = manifest.hooks.clone();
    if !manifest.author.name.is_empty() {
        info.author = Some(wire::PluginAuthor {
            name: manifest.author.name.clone(),
            url: manifest.author.url.clone(),
        });
    }
    info
}

/// The words a plugin speaks for one language, if it speaks it.
fn word_pack(project: &Project, one: &Installed, language: &str) -> Option<packs::Words> {
    let owner = format!("plugin {}", one.id);
    let all = packs::load(&project.root.join(plugin::DIR).join(&one.id), &owner).ok()?;
    all.pick(language).cloned()
}

/// A JSON answer, or the 500 that says it could not be written.
fn answer(result: Result<Response, serde_json::Error>) -> Response {
    match result {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kite-plugins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the directory");
        dir
    }

    fn install(root: &Path, id: &str, manifest: &str) -> std::path::PathBuf {
        let dir = root.join(plugin::DIR).join(id);
        std::fs::create_dir_all(&dir).expect("makes the plugin");
        std::fs::write(dir.join(plugin::MANIFEST), manifest).expect("writes the descriptor");
        dir
    }

    fn config(root: &Path, text: &str) {
        std::fs::write(root.join(kite_site::config::NAME), text).expect("writes the configuration");
    }

    fn probe(id: &str) -> String {
        format!(
            "id: {id}\nname: Probe\nversion: 1.0.0\napiVersion: {}\ninject:\n  - at: head\n    html: '<script src=\"https://giscus.app/client.js\"></script>'\n",
            plugin::API_VERSION
        )
    }

    fn project(root: &Path) -> std::sync::Arc<Project> {
        Project::open(root).expect("opens the project")
    }

    #[test]
    fn a_plugin_says_what_it_is_and_what_it_loads_from() {
        let root = scratch("info");
        install(&root, "probe", &probe("probe"));
        config(&root, "plugins:\n  enabled:\n    - probe\n");
        let project = project(&root);
        let all = installed(&root);
        let info = info(&project, &all[0], "");
        assert_eq!(info.name, "Probe");
        assert_eq!(info.version, "1.0.0");
        assert!(info.enabled);
        assert!(info.injects);
        assert_eq!(
            info.hosts,
            vec!["giscus.app".to_owned()],
            "read out of the code it injects"
        );
        assert_eq!(info.problem, "");
    }

    #[test]
    fn a_plugin_that_does_not_load_is_still_listed_and_named() {
        let root = scratch("broken");
        install(
            &root,
            "probe",
            &probe("probe").replace(plugin::API_VERSION, "kite/plugin/v0"),
        );
        config(&root, "site:\n  title: A Site\n");
        let project = project(&root);
        let all = installed(&root);
        assert_eq!(all.len(), 1);
        assert!(!all[0].usable());
        assert!(
            all[0].problem.contains("this build implements"),
            "the reason is the sentence the load gave: {}",
            all[0].problem
        );
        let info = info(&project, &all[0], "");
        assert_eq!(info.name, "Probe", "described as it was written");
        assert_eq!(info.version, "1.0.0");
        assert_eq!(info.hosts, Vec::<String>::new(), "and not said to load any");
    }

    #[test]
    fn the_sites_it_loads_from_are_declared_and_written_ones_sorted_once() {
        let root = scratch("hosts");
        let manifest = format!(
            "id: probe\nname: Probe\nversion: 1.0.0\napiVersion: {}\nhosts: [zeta.example.com, alpha.example.com]\ninject:\n  - at: head\n    html: '<script src=\"https://zeta.example.com/x.js\"></script><link href=\"//beta.example.com/a.css\">'\n",
            plugin::API_VERSION
        );
        install(&root, "probe", &manifest);
        let one = &installed(&root)[0];
        assert_eq!(
            one.manifest.as_ref().expect("loads").hosts(),
            vec![
                "alpha.example.com".to_owned(),
                "beta.example.com".to_owned(),
                "zeta.example.com".to_owned()
            ]
        );
    }

    #[test]
    fn what_kite_yaml_stores_for_a_plugin_is_named_and_the_rest_is_its_default() {
        let root = scratch("stored");
        install(
            &root,
            "probe",
            &format!(
                "id: probe\nname: Probe\nversion: 1.0.0\napiVersion: {}\nsettings:\n  - key: message\n    type: string\n    default: hello\n  - key: count\n    type: number\n    default: 2\ninject:\n  - at: head\n    html: <meta>\n",
                plugin::API_VERSION
            ),
        );
        config(
            &root,
            "plugins:\n  enabled:\n    - probe\n  settings:\n    probe:\n      message: there\n      nonsense: x\n",
        );
        let project = project(&root);
        let one = &installed(&root)[0];
        let manifest = one.manifest.as_ref().expect("loads");
        let stored = &project.config.plugins.settings["probe"];
        assert!(
            one.manifest
                .as_ref()
                .expect("loads")
                .settings
                .field("message")
                .is_some()
        );
        let values = manifest.settings.resolve(stored);
        assert_eq!(
            values.get("message"),
            Some(&kite_site::config::Any::Str("there".to_owned())),
            "what the site stored"
        );
        assert!(
            values.contains_key("count"),
            "and the plugin's default for what it did not"
        );
        assert!(
            values.contains_key("nonsense"),
            "a stored key the plugin does not declare is passed through"
        );
    }

    #[test]
    fn a_plugin_whose_words_cannot_be_read_does_not_load() {
        // A pack the studio cannot read is a plugin the studio cannot describe,
        // which Go refuses at load time rather than at the first request.
        let root = scratch("words");
        let dir = install(&root, "probe", &probe("probe"));
        std::fs::create_dir_all(dir.join(packs::DIR)).expect("makes the directory");
        std::fs::write(dir.join(packs::DIR).join("english.yaml"), "title: x\n")
            .expect("writes the pack");
        let all = installed(&root);
        assert_eq!(
            all[0].problem,
            "plugin probe: i18n/english.yaml is not named after a language, as zh-CN.yaml is"
        );
        // And the descriptor is still read, so the row has a name.
        assert_eq!(all[0].manifest.as_ref().expect("is read").name, "Probe");
    }
}
