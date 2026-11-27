//! The themes a site can choose from, and what the one it chose can be
//! configured with.
//!
//! Three questions, one answer each: what is installed, what is this one, and
//! what does its picture look like. All three are about the project on disk
//! rather than about a running build, so none of them draws a page.
//!
//! A theme that cannot be drawn is listed with the reason rather than left out.
//! A theme that has quietly vanished from a list is harder to fix than one that
//! says what is wrong with it -- and the reason this build gives for a theme
//! written for Go's templates is a different sentence from the Go side's, which
//! is the one place the two disagree here (see `render::theme`).

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use kite_site::schema::Values as _;

use crate::contents::{self, State};
use crate::project::Project;
use crate::themecmd::{self, Installed};
use crate::wire;
use crate::{api, packs, theme};

/// `GET /api/v1/themes`.
pub async fn list(state: &State, headers: &HeaderMap) -> Response {
    let project = state.project().await;
    let language = crate::apps::handlers::language(headers);
    let installed = themecmd::themes(&project.root);
    let items: Vec<wire::ThemeInfo> = installed
        .iter()
        .map(|one| info(&project, &installed, one, &language))
        .collect();
    answer(api::succeed(&wire::List::whole(items)))
}

/// `GET /api/v1/themes/{name}`: the theme, the settings form it declares, and
/// what it would read from `theme.settings`.
pub async fn get(state: &State, name: &str, headers: &HeaderMap) -> Response {
    let project = state.project().await;
    let installed = themecmd::themes(&project.root);
    let Some(one) = installed.iter().find(|one| one.name == name) else {
        return missing(name);
    };
    let language = crate::apps::handlers::language(headers);
    let info = info(&project, &installed, one, &language);

    // A theme that cannot be drawn still answers: its name, its reason, and an
    // empty form. Answering 404 instead would say the directory is not there,
    // which is the one thing that is certainly untrue.
    let (schema, values, stored, layouts) = match (&one.manifest, one.problem.is_empty()) {
        (Some(manifest), true) => {
            let words = word_pack(&project, one, &language);
            let theme = manifest.localized(words.as_ref());
            (
                theme.settings.clone(),
                theme.settings.resolve(&project.config.theme.settings),
                stored_keys(&theme.settings, &project.config.theme.settings),
                crate::content_types::layouts_for(&theme.layouts, ""),
            )
        }
        _ => (Vec::new(), BTreeMap::new(), Vec::new(), Vec::new()),
    };
    let detail = wire::ThemeDetail {
        info,
        schema,
        values,
        stored,
        layouts,
    };
    let mut response = match api::succeed(&detail) {
        Ok(response) => response,
        Err(err) => return contents::internal(err.into()),
    };
    // Settings saved from this description go back with this revision: it is
    // the configuration file's, so an edit made while a form was open is a
    // conflict rather than a silent overwrite.
    match HeaderValue::from_str(&format!("\"{}\"", project.revision)) {
        Ok(etag) => {
            response.headers_mut().insert(header::ETAG, etag);
            response
        }
        Err(err) => contents::internal(err.into()),
    }
}

/// `GET /api/v1/themes/{name}/screenshot`.
///
/// The bytes of the picture the theme ships, if it ships one. This is not a
/// static file and does not go through the static file handler: it lives inside
/// a theme rather than under a site's public directory, so it is read here and
/// answered with the plain rules of `http.ServeContent` -- a modification time
/// of nothing, and a tag made of the bytes themselves, so that a browser holding
/// an older picture of the same theme is told it has changed.
pub async fn screenshot(state: &State, name: &str) -> Response {
    let project = state.project().await;
    let installed = themecmd::themes(&project.root);
    let Some(one) = installed.iter().find(|one| one.name == name) else {
        return missing(name);
    };
    if one.problem.is_empty()
        && let Some(manifest) = &one.manifest
    {
        let dir = dir_of(&project, one);
        if let Some(file) = theme::screenshot_path(dir.as_deref(), manifest) {
            return match read_picture(dir.as_deref(), &file) {
                Some(bytes) => picture(&file, bytes),
                None => api::fail(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "this theme has no screenshot",
                ),
            };
        }
    }
    api::fail(
        StatusCode::NOT_FOUND,
        "not_found",
        "this theme has no screenshot",
    )
}

/// One theme as the list and the detail describe it.
fn info(
    project: &Project,
    installed: &[Installed],
    one: &Installed,
    language: &str,
) -> wire::ThemeInfo {
    let mut info = wire::ThemeInfo {
        name: one.name.clone(),
        // A theme is called by its name when it has no title of its own.
        title: one.name.clone(),
        version: String::new(),
        description: String::new(),
        author: None,
        license: String::new(),
        homepage: String::new(),
        tags: Vec::new(),
        requires: String::new(),
        builtin: one.builtin,
        active: active(installed, one, &project.config.theme.name),
        screenshot: String::new(),
        problem: one.problem.clone(),
    };
    let drawable = one.problem.is_empty();
    let manifest = match &one.manifest {
        None => return info,
        Some(manifest) if drawable => {
            // Where the picture is served, if there is one to serve. A theme
            // that cannot be drawn has no address to serve anything at.
            let dir = dir_of(project, one);
            if theme::screenshot_path(dir.as_deref(), manifest).is_some() {
                info.screenshot = format!(
                    "{}/themes/{}/screenshot",
                    api::PREFIX,
                    crate::url::path_escape(&one.name)
                );
            }
            manifest.localized(word_pack(project, one, language).as_ref())
        }
        // A theme that cannot be drawn is still described as it was written:
        // its version and title are how a person recognises the directory.
        Some(manifest) => manifest.clone(),
    };
    if !manifest.title.is_empty() {
        info.title = manifest.title.clone();
    }
    info.version = manifest.version.clone();
    info.description = manifest.description.clone();
    info.license = manifest.license.clone();
    info.homepage = manifest.homepage.clone();
    info.tags = manifest.tags.clone();
    info.requires = manifest.requires.clone();
    if !manifest.author.name.is_empty() {
        info.author = Some(wire::ThemeAuthor {
            name: manifest.author.name.clone(),
            url: manifest.author.url.clone(),
        });
    }
    info
}

/// The theme in use: the one `theme.name` names, unless a directory has hidden
/// the built-in theme's name, in which case the name always means the one in the
/// binary and the directory can never be the one in use.
///
/// This is the same test `theme list` puts a `*` beside, so the two cannot
/// disagree about which theme a site is built with.
fn active(installed: &[Installed], one: &Installed, chosen: &str) -> bool {
    one.name == chosen
        && (one.builtin
            || !installed
                .iter()
                .any(|other| other.builtin && other.name == one.name))
}

/// Where a theme's files are, or `None` when they are in the binary.
fn dir_of(project: &Project, one: &Installed) -> Option<std::path::PathBuf> {
    match one.builtin {
        true => None,
        false => Some(project.root.join(theme::DIR).join(&one.name)),
    }
}

/// The words a theme speaks for one language, if it speaks it.
fn word_pack(project: &Project, one: &Installed, language: &str) -> Option<packs::Words> {
    let all = match one.builtin {
        true => packs::builtin(crate::render::theme::FILES),
        false => {
            let owner = format!("theme {}", one.name);
            packs::load(&project.root.join(theme::DIR).join(&one.name), &owner).ok()?
        }
    };
    all.pick(language).cloned()
}

/// The settings `kite.yaml` holds a value for, and the theme declares.
///
/// The others are the theme's defaults, which follow the theme when it changes
/// them: a form that calls every field stored would make a theme's own change of
/// default invisible.
fn stored_keys(
    schema: &kite_site::schema::Schema,
    stored: &BTreeMap<String, kite_site::config::Any>,
) -> Vec<String> {
    stored
        .keys()
        .filter(|key| schema.field(key).is_some())
        .cloned()
        .collect()
}

/// The bytes of a theme's picture: from its directory, or from the binary.
fn read_picture(dir: Option<&std::path::Path>, file: &str) -> Option<Vec<u8>> {
    let Some(dir) = dir else {
        return match crate::render::theme::FILES
            .iter()
            .find(|(name, _)| *name == file)
        {
            Some((_, text)) => Some(text.as_bytes().to_vec()),
            None if file == theme::BUILTIN_SCREENSHOT_NAME => {
                Some(theme::BUILTIN_SCREENSHOT.to_vec())
            }
            None => None,
        };
    };
    std::fs::read(dir.join(file)).ok()
}

/// A picture, answered the way `http.ServeContent` answers one with no
/// modification time: its bytes, a tag made of their hash, and no caching
/// promise beyond the browser checking again.
fn picture(file: &str, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes.clone()));
    let headers = response.headers_mut();
    if let Some(kind) = crate::render::static_files::kind_of(file) {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    // The first eight bytes of the hash are enough to tell two pictures apart,
    // and short enough to read: this is `etag` in the Go side, computed over the
    // bytes rather than over the configuration.
    let tag = format!("\"{}\"", &crate::apps::client::sum(&bytes)[..16]);
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        headers.insert(header::ETAG, tag);
    }
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&bytes.len().to_string()).expect("a length is a header"),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    *response.status_mut() = StatusCode::OK;
    response
}

/// The answer for a theme that is not installed, in the words the Go side uses.
fn missing(name: &str) -> Response {
    api::fail(
        StatusCode::NOT_FOUND,
        "not_found",
        &format!("no theme of that name is installed: {name}"),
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

    /// A project directory holding a theme made of this build's own templates.
    fn site(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kite-themes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the directory");
        dir
    }

    fn install(root: &std::path::Path, name: &str) {
        let dir = root.join(theme::DIR).join(name);
        std::fs::create_dir_all(&dir).expect("makes the theme");
        for (file, text) in crate::render::theme::FILES {
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("makes the directory");
            }
            std::fs::write(path, text).expect("writes the template");
        }
        std::fs::write(dir.join(theme::MANIFEST), theme::DEFAULT).expect("writes the manifest");
        // The descriptor names this picture, so a theme without it has nothing
        // to serve and no address to serve it at.
        std::fs::write(
            dir.join(theme::BUILTIN_SCREENSHOT_NAME),
            theme::BUILTIN_SCREENSHOT,
        )
        .expect("writes the picture");
    }

    fn config(root: &std::path::Path, text: &str) {
        std::fs::write(root.join(kite_site::config::NAME), text).expect("writes the configuration");
    }

    fn project(root: &std::path::Path) -> std::sync::Arc<Project> {
        Project::open(root).expect("opens the project")
    }

    #[test]
    fn the_theme_in_use_is_the_one_the_site_names() {
        let root = site("active");
        install(&root, "paper");
        config(&root, "theme:\n  name: paper\n");
        let project = project(&root);
        let installed = themecmd::themes(&root);
        let one = |name: &str| {
            let one = installed
                .iter()
                .find(|one| one.name == name)
                .expect("is installed");
            info(&project, &installed, one, "")
        };
        assert!(one("paper").active);
        assert!(!one(theme::BUILTIN).active);
        assert_eq!(one("paper").title, "Kite Default");
        assert_eq!(
            one("paper").screenshot,
            "/api/v1/themes/paper/screenshot",
            "a theme this build can draw has its picture served"
        );
    }

    #[test]
    fn a_directory_named_after_the_built_in_theme_is_never_the_one_in_use() {
        // `theme.name: default` always means the theme in the binary, so the
        // directory of that name can never be what a site is built with.
        let root = site("shadow");
        install(&root, theme::BUILTIN);
        config(&root, &format!("theme:\n  name: {}\n", theme::BUILTIN));
        let project = project(&root);
        let installed = themecmd::themes(&root);
        let rows: Vec<&Installed> = installed
            .iter()
            .filter(|one| one.name == theme::BUILTIN)
            .collect();
        assert_eq!(rows.len(), 2, "both the binary's and the directory's");
        assert!(rows[0].builtin);
        assert!(rows[0].problem.is_empty(), "the built-in one draws");
        assert!(
            active(&installed, rows[0], &project.config.theme.name),
            "the name means the one in the binary"
        );
        assert!(
            !active(&installed, rows[1], &project.config.theme.name),
            "and so never the directory's"
        );
    }

    #[test]
    fn a_theme_that_cannot_be_drawn_is_described_as_it_was_written() {
        // A theme written for Go's templates parses and says what it is; what it
        // cannot do is draw. Its title and version still name the directory.
        let root = site("broken");
        let dir = root.join(theme::DIR).join("legacy");
        std::fs::create_dir_all(dir.join("layouts")).expect("makes the directory");
        std::fs::write(dir.join(theme::MANIFEST), theme::DEFAULT).expect("writes the manifest");
        config(&root, "theme:\n  name: default\n");
        let project = project(&root);
        let installed = themecmd::themes(&root);
        let one = installed
            .iter()
            .find(|one| one.name == "legacy")
            .expect("is listed");
        let info = info(&project, &installed, one, "");
        assert_eq!(info.problem, one.problem);
        assert_eq!(
            info.screenshot, "",
            "a theme that cannot be drawn has nothing to serve"
        );
        assert_eq!(
            info.title, "Kite Default",
            "described as it was written, not left blank"
        );
        assert_eq!(info.version, "0.8.0");
        assert_eq!(info.license, "Apache-2.0");
        assert_eq!(info.tags, vec!["blog", "serif", "dark mode"]);
    }

    #[test]
    fn what_kite_yaml_stores_is_named_and_the_rest_is_the_themes_default() {
        let root = site("stored");
        config(&root, "theme:\n  name: default\n");
        let schema = theme::open(&root, theme::BUILTIN)
            .expect("reads the built-in manifest")
            .settings;
        // Nothing stored: every value is the theme's own default, and nothing is
        // one of the settings the site stores.
        let nothing = BTreeMap::new();
        assert!(stored_keys(&schema, &nothing).is_empty());
        assert_eq!(
            schema.resolve(&nothing).get("accent"),
            Some(&kite_site::config::Any::Str("#7d5c3c".to_owned())),
            "the default the theme draws with"
        );

        let mut stored = BTreeMap::new();
        stored.insert(
            "accent".to_owned(),
            kite_site::config::Any::Str("#000000".to_owned()),
        );
        // A key the theme does not declare is passed through to the values, but
        // it is not one of the settings the site stores.
        stored.insert(
            "nonsense".to_owned(),
            kite_site::config::Any::Str("x".to_owned()),
        );
        assert_eq!(stored_keys(&schema, &stored), vec!["accent".to_owned()]);
        let values = schema.resolve(&stored);
        assert_eq!(
            values.get("accent"),
            Some(&kite_site::config::Any::Str("#000000".to_owned())),
            "what the site stored wins over the default"
        );
    }

    #[test]
    fn the_picture_of_the_built_in_theme_is_the_file_beside_its_manifest() {
        let root = site("picture");
        config(&root, "theme:\n  name: default\n");
        let installed = themecmd::themes(&root);
        let one = &installed[0];
        let path = theme::screenshot_path(None, one.manifest.as_ref().expect("has a manifest"))
            .expect("has a picture");
        assert_eq!(path, theme::BUILTIN_SCREENSHOT_NAME);
        let bytes = read_picture(None, &path).expect("is in the binary");
        assert_eq!(bytes.len(), 23_220, "the picture the Go side ships too");
        // The same file the repository keeps, rather than a copy of it.
        let beside = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../themes/default/screenshot.webp");
        let on_disk = std::fs::read(&beside).expect("is in the repository");
        assert_eq!(
            crate::apps::client::sum(&bytes),
            crate::apps::client::sum(&on_disk),
            "one file, seen from the binary and from the repository"
        );
    }
}
