//! The plugins a site has installed, what each one is, and what it asks to be
//! configured with.
//!
//! A plugin is listed whether or not this build can run it, with the reason in
//! the same field the Go side puts it in. The list is what the studio draws the
//! "nothing installed" screen from, and a plugin whose directory is there is a
//! plugin the owner has: leaving it out would make the next build's refusal look
//! like a site with nothing in `plugins/`.
//!
//! The write side -- installing, removing, turning on -- is below the reads,
//! because it is the same store a theme goes through: a package is judged
//! before a byte of it is written (`package::put`), and the lock file follows
//! what was actually written.

use std::collections::BTreeMap;
use std::path::Path;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::response::Response;
use kite_site::schema::Values as _;

use crate::contents::{self, State};
use crate::project::Project;
use crate::wire;
use crate::{api, multipart, package, packs, plugin};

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
///
/// The id names the row, and everything else comes from the descriptor as it
/// was written: a plugin this build cannot run is still described by it, since
/// the version and the name are how a person recognises which directory is at
/// fault.
fn info(project: &Project, one: &Installed, language: &str) -> wire::PluginInfo {
    let words = word_pack(project, one, language);
    describe(
        &one.id,
        one.manifest.as_ref(),
        one.usable(),
        &one.problem,
        project.config.plugins.enabled.contains(&one.id),
        words.as_ref(),
    )
}

/// The one description an installed plugin and an uploaded one are given: the
/// same fields, from the same rules, so that a 409 carrying both cannot show
/// two differently shaped rows for the same plugin.
fn describe(
    id: &str,
    manifest: Option<&plugin::Manifest>,
    usable: bool,
    problem: &str,
    enabled: bool,
    words: Option<&packs::Words>,
) -> wire::PluginInfo {
    let mut info = wire::PluginInfo {
        id: id.to_owned(),
        // A plugin is called by its id when it has no name of its own.
        name: id.to_owned(),
        version: String::new(),
        description: String::new(),
        author: None,
        license: String::new(),
        homepage: String::new(),
        requires: String::new(),
        enabled,
        injects: false,
        hooks: Vec::new(),
        hosts: Vec::new(),
        problem: problem.to_owned(),
    };
    let manifest = match (manifest, usable) {
        (None, _) => return info,
        (Some(manifest), true) => {
            // The other sites its code has visitors load from are worth saying
            // before it is turned on, so they are read out of the descriptor as
            // written rather than from a translation of it.
            info.hosts = manifest.hosts();
            manifest.localized(words)
        }
        // A plugin this build cannot run is still read: its declared name and
        // version are what tells an author which one is at fault.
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

/// `POST /api/v1/plugins`: a plugin installed from the zip archive a request
/// carries. One of the same id is replaced only when the request says
/// `replace=true`.
///
/// The order is the theme install's, because it is the same store: is this a
/// plugin at all, is its descriptor one this build can read, is its id a
/// directory, is that directory one of its own, and only then is the first
/// byte written.
pub async fn install(state: &State, query: &str, headers: &HeaderMap, body: Body) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let found = match multipart::part(headers, body, "file", MAX_ARCHIVE).await {
        Ok(bytes) => bytes,
        Err(multipart::Why::TooLarge) => {
            return api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                &format!("a plugin archive may be at most {} MB", MAX_ARCHIVE >> 20),
            );
        }
        Err(multipart::Why::NoPart) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "file",
                "send the plugin as a zip archive in multipart form data under the name \"file\"",
            );
        }
    };

    let files = match crate::archive::unpack(
        &found,
        "plugin",
        plugin::MANIFEST,
        crate::apps::install::MAX_SIZE,
        crate::apps::install::MAX_FILES,
    ) {
        Ok(files) => files,
        Err(said) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", "file", &said);
        }
    };
    // A descriptor this build cannot read is refused before anything is
    // written: the id it gives itself is the directory it would live in, so a
    // plugin nobody can turn on must not leave a directory behind.
    let uploaded = match plugin::installable(&files) {
        Ok(manifest) => manifest,
        Err(said) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", "file", &said);
        }
    };
    let id = uploaded.id.clone();

    let project = state.project().await;
    let language = crate::apps::handlers::language(headers);
    let all = installed(&project.root);
    let existing = all.iter().find(|one| one.id == id);
    if let Some(one) = existing
        && api::parameter(query, "replace").as_deref() != Some("true")
    {
        // Both versions go out, so the studio can show what is kept beside
        // what was sent rather than asking the author to remember.
        let fresh = uploaded_plugin(&uploaded, &files, &language);
        return conflict_answer(
            &format!("{id} is already installed; send replace=true to replace it"),
            &info(&project, one, &language),
            &fresh,
        );
    }

    let replace = existing.is_some();
    let op = package::Put {
        kind: crate::kind::Kind::Plugin,
        name: &id,
        files: &files,
        replace,
        // An upload came from nowhere Kite can look for updates.
        origin: None,
    };
    if let Err(refusal) = package::put(&project.root, &op) {
        return refused(refusal);
    }

    let after = state.project().await;
    let Some(one) = installed(&after.root).into_iter().find(|one| one.id == id) else {
        return contents::internal(anyhow::anyhow!("api: the store wrote nothing"));
    };
    match api::succeed_with(StatusCode::CREATED, &info(&after, &one, &language)) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// `PUT /api/v1/plugins/{id}/enabled`: a plugin turned on, after the ones already
/// on, or off.
///
/// The switch is `plugins.enabled` changed by one, and the order is the order a
/// build runs them in, so turning one on puts it at the end. What cannot be
/// turned on is refused here rather than left for the next build to find.
pub async fn switch(state: &State, headers: &HeaderMap, id: &str, body: Body) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let project = state.project().await;
    let all = installed(&project.root);
    let Some(one) = all.iter().find(|one| one.id == id) else {
        return missing(id);
    };
    // The body is read before the switch is decided, as Go reads it: a body
    // that is not a switch at all is a refusal whether or not the list would
    // have had to move.
    let asked = match Switch::read(body).await {
        Ok(asked) => asked,
        Err(refusal) => return *refusal,
    };

    let was = &project.config.plugins.enabled;
    let on = was.contains(&one.id);
    let changed = match (asked.enabled, on) {
        (true, false) => {
            // A plugin that cannot be run is not turned on: the next build
            // would refuse it, and the studio would have shown a switch that
            // did nothing.
            if !one.usable() {
                return api::fail(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    &format!("{} cannot be used: {}", one.id, one.problem),
                );
            }
            let mut next = was.clone();
            next.push(one.id.clone());
            Some(next)
        }
        (false, true) => Some(
            was.iter()
                .filter(|one| one.as_str() != id)
                .cloned()
                .collect(),
        ),
        // Already where it was asked to be: an answer, not a write.
        _ => None,
    };
    if let Some(enabled) = changed {
        // The list is written by the same function the `plugin enable` command
        // calls, so a site switched from the studio and one switched from a
        // terminal write the same bytes.
        if let Err(err) = crate::plugincmd::set_enabled(&project.root, &enabled) {
            return contents::internal(err);
        }
    }

    let after = state.project().await;
    let Some(now) = installed(&after.root).into_iter().find(|one| one.id == id) else {
        return contents::internal(anyhow::anyhow!("api: the store wrote nothing"));
    };
    let language = crate::apps::handlers::language(headers);
    match api::succeed(&info(&after, &now, &language)) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// `DELETE /api/v1/plugins/{id}`: a plugin removed. One the site runs stays,
/// because removing it would leave a build that refuses the file it names.
pub async fn remove(state: &State, id: &str) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let project = state.project().await;
    let all = installed(&project.root);
    let Some(one) = all.iter().find(|one| one.id == id) else {
        return missing(id);
    };
    if project.config.plugins.enabled.contains(&one.id) {
        return api::fail(
            StatusCode::CONFLICT,
            "conflict",
            "the plugin is turned on; turn it off before removing it",
        );
    }
    let id = one.id.clone();
    if let Err(refusal) = package::remove(&project.root, crate::kind::Kind::Plugin, &id) {
        return refused(refusal);
    }
    StatusCode::NO_CONTENT.into_response()
}

/// What a switch asks for, as `PUT /plugins/{id}/enabled` carries it.
struct PluginSwitch {
    enabled: bool,
}

/// Reading a switch out of a request body, in the words Go's decoder uses.
///
/// It is done here rather than through [`crate::api::read`] because the object
/// shape is part of the rule: `serde` reads an array into a struct by position,
/// so `[true]` would arrive as a switch and turn a plugin on. Go refuses it as
/// `json: cannot unmarshal array into Go value of type api.PluginSwitch`, and so
/// does this.
struct Switch;

impl Switch {
    async fn read(body: Body) -> Result<PluginSwitch, Box<Response>> {
        /// The size a save may be; a switch is two words.
        const MAX_BODY: usize = 8 << 20;

        let bytes = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| {
            Box::new(api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                "the body is too large",
            ))
        })?;
        let malformed = |message: String| {
            Box::new(api::fail(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &format!("malformed body: {message}"),
            ))
        };
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Err(malformed("EOF".to_owned()));
        }
        let found: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|err| malformed(crate::draft::without_position(&err)))?;
        // Go's decoder reads `null` as "no field was set", which for a switch
        // leaves `enabled` false; every other non-object is a different shape.
        match &found {
            serde_json::Value::Null => Ok(PluginSwitch { enabled: false }),
            serde_json::Value::Object(entries) => {
                let mut asked = PluginSwitch { enabled: false };
                for (key, value) in entries {
                    match key.as_str() {
                        "enabled" => match value {
                            serde_json::Value::Bool(flag) => asked.enabled = *flag,
                            other => {
                                return Err(malformed(format!(
                                    "json: cannot unmarshal {} into Go struct field PluginSwitch.enabled of type bool",
                                    crate::wire::json_kind(other)
                                )));
                            }
                        },
                        other => return Err(malformed(format!("json: unknown field {other:?}"))),
                    }
                }
                // A field nobody sent is Go's zero value, which is a switch off.
                Ok(asked)
            }
            other => Err(malformed(format!(
                "json: cannot unmarshal {} into Go value of type api.PluginSwitch",
                crate::wire::json_kind(other)
            ))),
        }
    }
}

/// The most a plugin archive may be as sent. The Go side's `plugin.MaxArchive`.
const MAX_ARCHIVE: usize = 64 << 20;

/// The refusal every write starts with, said the same way by each of them.
fn read_only(state: &State) -> Option<Response> {
    (!state.writable).then(|| {
        api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        )
    })
}

/// A package the store refused, in the status its own words name.
fn refused(refusal: package::Refusal) -> Response {
    match refusal {
        package::Refusal::Invalid(said) => {
            api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said)
        }
        package::Refusal::NotFound(said) => api::fail(StatusCode::NOT_FOUND, "not_found", &said),
        package::Refusal::Other(said) => contents::internal(anyhow::anyhow!(said)),
    }
}

/// The answer for a plugin nobody is installed under that id.
fn missing(id: &str) -> Response {
    api::fail(
        StatusCode::NOT_FOUND,
        "not_found",
        &format!("no plugin of that id is installed: {id}"),
    )
}

/// The 409 an install of an installed plugin is answered with: both versions,
/// because "replace it?" is a question about what is kept as much as what came.
fn conflict_answer(said: &str, kept: &wire::PluginInfo, fresh: &wire::PluginInfo) -> Response {
    #[derive(serde::Serialize)]
    struct Exists<'a> {
        error: Detail,
        installed: &'a wire::PluginInfo,
        uploaded: &'a wire::PluginInfo,
    }
    #[derive(serde::Serialize)]
    struct Detail {
        code: &'static str,
        message: String,
    }
    match api::succeed_with(
        StatusCode::CONFLICT,
        &Exists {
            error: Detail {
                code: "conflict",
                message: said.to_owned(),
            },
            installed: kept,
            uploaded: fresh,
        },
    ) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A plugin that has just been uploaded and is not on disk yet: described from
/// the files it arrived as, since the studio never saw a directory for it.
///
/// Being on disk is what `enabled` is about, so an upload answers false there
/// even when the site's list names an id — the row is about the copy that
/// arrived, not about the one it would replace.
fn uploaded_plugin(
    manifest: &plugin::Manifest,
    files: &BTreeMap<String, Vec<u8>>,
    language: &str,
) -> wire::PluginInfo {
    let words = packs::check(files, &format!("plugin {}", manifest.id))
        .ok()
        .and_then(|all| all.pick(language).cloned());
    describe(
        &manifest.id,
        Some(manifest),
        true,
        "",
        false,
        words.as_ref(),
    )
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
