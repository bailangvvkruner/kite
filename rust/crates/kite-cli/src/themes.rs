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
//!
//! A theme also arrives and leaves here: an archive is judged before a single
//! file of it is written, and a directory leaves only if it is neither the one
//! Kite ships with nor the one the site is drawn with.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kite_site::schema::Values as _;

use crate::contents::{self, State};
use crate::project::Project;
use crate::themecmd::{self, Installed};
use crate::wire;
use crate::{api, package, packs, theme};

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
            let where_ = match dir_of(&project, one) {
                Some(dir) => Where::Dir(dir),
                None => Where::Builtin,
            };
            let words = word_pack(&where_, &one.name, &language);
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

/// `POST /api/v1/themes`: a theme installed from the zip archive a request
/// carries. One of the same name is replaced only when the request asks for
/// that with `replace=true`.
///
/// The order of the checks is the Go side's, and it is the order of what a
/// person can act on: is this a theme at all, can it be built, is its name a
/// directory, and is that directory one of its own rather than Kite's.
pub async fn install(state: &State, query: &str, headers: &HeaderMap, body: Body) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let found = match crate::multipart::part(headers, body, "file", MAX_ARCHIVE).await {
        Ok(bytes) => bytes,
        Err(crate::multipart::Why::TooLarge) => {
            return api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                &format!("a theme archive may be at most {} MB", MAX_ARCHIVE >> 20),
            );
        }
        Err(crate::multipart::Why::NoPart) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "file",
                "send the theme as a zip archive in multipart form data under the name \"file\"",
            );
        }
    };

    let files = match crate::archive::unpack(
        &found,
        "theme",
        theme::MANIFEST,
        crate::apps::install::MAX_SIZE,
        crate::apps::install::MAX_FILES,
    ) {
        Ok(files) => files,
        Err(said) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", "file", &said);
        }
    };
    // Judge the archive before a single one of its files is written: what it
    // says it is has to be a theme this build can draw, under a name that can be
    // a directory. Anything it refuses here leaves the project as it was, which
    // is what lets a person fix the archive and send it again.
    let uploaded = match theme::installable(&files) {
        Ok(manifest) => manifest,
        Err(said) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", "file", &said);
        }
    };
    let name = uploaded.name.clone();

    let project = state.project().await;
    let installed = themecmd::themes(&project.root);
    // A name that is the built-in theme's was refused above, as Go refuses it,
    // so what is left to find here is the installed theme of that name, if any.
    let existing = installed.iter().find(|one| one.name == name);
    if let Some(one) = existing
        && api::parameter(query, "replace").as_deref() != Some("true")
    {
        let fresh = uploaded_theme(
            &project,
            &installed,
            &uploaded,
            &files,
            &crate::apps::handlers::language(headers),
        );
        let kept = info(
            &project,
            &installed,
            one,
            &crate::apps::handlers::language(headers),
        );
        return conflict_answer(
            &format!("{name} is already installed; send replace=true to replace it"),
            &kept,
            &fresh,
        );
    }

    let replace = existing.is_some();
    let op = package::Put {
        kind: crate::kind::Kind::Theme,
        name: &name,
        files: &files,
        replace,
        // An upload came from nowhere Kite can look: whatever an earlier copy
        // recorded is dropped, because a theme from a zip has no update to
        // offer.
        origin: None,
    };
    if let Err(refusal) = package::put(&project.root, &op) {
        return refused(refusal);
    }

    // The answer describes the theme as the files now hold it, which is how the
    // Go side answers too: it reads the site again rather than describing what
    // it meant to write.
    let after = state.project().await;
    let now = themecmd::themes(&after.root);
    let Some(one) = now.iter().find(|one| one.name == name && !one.builtin) else {
        return contents::internal(anyhow::anyhow!("api: the store wrote nothing"));
    };
    let described = info(&after, &now, one, &crate::apps::handlers::language(headers));
    match api::succeed_with(StatusCode::CREATED, &described) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// `DELETE /api/v1/themes/{name}`: a theme taken away. The one built into Kite
/// and the one in use stay.
pub async fn remove(state: &State, name: &str) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let project = state.project().await;
    let installed = themecmd::themes(&project.root);
    let Some(one) = installed.iter().find(|one| one.name == name) else {
        return missing(name);
    };
    if one.builtin {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "the theme built into Kite cannot be removed",
        );
    }
    if active(
        &installed,
        &one.name,
        one.builtin,
        &project.config.theme.name,
    ) {
        return api::fail(
            StatusCode::CONFLICT,
            "conflict",
            "the theme in use cannot be removed; switch to another one first",
        );
    }
    let name = one.name.clone();
    if let Err(refusal) = package::remove(&project.root, crate::kind::Kind::Theme, &name) {
        return refused(refusal);
    }
    StatusCode::NO_CONTENT.into_response()
}

/// The most a theme archive may be as sent. The Go side's `theme.MaxArchive`.
///
/// The files a theme may hold once unpacked is a larger bound and lives with
/// the package rules (`apps::install`), which an installed package is held to
/// whichever way it arrived.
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
///
/// The store's refusals carry the Go side's `content:` prefixes, which are also
/// how the API tells "what you sent is wrong" from "it is not there" from "the
/// store broke": one 400, one 404, and one 500 with its detail logged rather
/// than answered.
fn refused(refusal: package::Refusal) -> Response {
    match refusal {
        package::Refusal::Invalid(said) => {
            api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said)
        }
        package::Refusal::NotFound(said) => api::fail(StatusCode::NOT_FOUND, "not_found", &said),
        package::Refusal::Other(said) => contents::internal(anyhow::anyhow!(said)),
    }
}

/// The answer for an install of a theme that is installed and may not be
/// replaced without being asked.
///
/// Both versions go out, so the studio can show what is there beside what was
/// sent rather than asking the author to remember what they have.
fn conflict_answer(said: &str, kept: &wire::ThemeInfo, fresh: &wire::ThemeInfo) -> Response {
    #[derive(serde::Serialize)]
    struct Exists<'a> {
        error: Detail,
        installed: &'a wire::ThemeInfo,
        uploaded: &'a wire::ThemeInfo,
    }
    #[derive(serde::Serialize)]
    struct Detail {
        code: &'static str,
        message: String,
    }
    let body = serde_json::to_vec(&Exists {
        error: Detail {
            code: "conflict",
            message: said.to_owned(),
        },
        installed: kept,
        uploaded: fresh,
    });
    match body {
        Ok(mut body) => {
            body.push(b'\n');
            (
                StatusCode::CONFLICT,
                [
                    (header::CONTENT_TYPE, "application/json; charset=utf-8"),
                    // Admin data is never cacheable: the files under it change
                    // while the browser holds the page open.
                    (header::CACHE_CONTROL, "no-store"),
                ],
                crate::wire::go_escape(&body),
            )
                .into_response()
        }
        Err(err) => contents::internal(err.into()),
    }
}

/// Where a theme's files are, which is what describing one needs.
///
/// The built-in theme is in the binary, an installed one is a directory, and one
/// that has just been uploaded is still an archive. The three are described by
/// the same rules, so they are one description with a different source rather
/// than three that could drift apart.
#[derive(Clone)]
enum Where<'a> {
    Builtin,
    Dir(std::path::PathBuf),
    Files(&'a BTreeMap<String, Vec<u8>>),
}

/// One theme as the list and the detail describe it.
fn info(
    project: &Project,
    installed: &[Installed],
    one: &Installed,
    language: &str,
) -> wire::ThemeInfo {
    let where_ = match (&one.builtin, dir_of(project, one)) {
        (true, _) => Where::Builtin,
        (_, Some(dir)) => Where::Dir(dir),
        (_, None) => Where::Builtin,
    };
    describe(
        project,
        installed,
        &one.name,
        one.builtin,
        one.manifest.as_ref(),
        &one.problem,
        one.problem.is_empty(),
        &where_,
        language,
    )
}

/// A theme that has just been uploaded and is not on disk yet: what an installed
/// one says, except that it is not installed and is not the one in use.
///
/// It is described here rather than by writing it and reading it back because
/// the answer to an install that needs `replace=true` is about a theme nobody
/// has agreed to keep.
fn uploaded_theme(
    project: &Project,
    installed: &[Installed],
    manifest: &theme::Manifest,
    files: &BTreeMap<String, Vec<u8>>,
    language: &str,
) -> wire::ThemeInfo {
    describe(
        project,
        installed,
        &manifest.name,
        false,
        Some(manifest),
        "",
        true,
        &Where::Files(files),
        language,
    )
}

/// The one description both an installed theme and an uploaded one are given.
#[allow(clippy::too_many_arguments)]
fn describe(
    project: &Project,
    installed: &[Installed],
    name: &str,
    builtin: bool,
    manifest: Option<&theme::Manifest>,
    problem: &str,
    drawable: bool,
    where_: &Where<'_>,
    language: &str,
) -> wire::ThemeInfo {
    let mut info = wire::ThemeInfo {
        name: name.to_owned(),
        // A theme is called by its name when it has no title of its own.
        title: name.to_owned(),
        version: String::new(),
        description: String::new(),
        author: None,
        license: String::new(),
        homepage: String::new(),
        tags: Vec::new(),
        requires: String::new(),
        builtin,
        active: active(installed, name, builtin, &project.config.theme.name),
        screenshot: String::new(),
        problem: problem.to_owned(),
    };
    let manifest = match manifest {
        None => return info,
        Some(manifest) if drawable => {
            // Where the picture is served, if there is one to serve. A theme
            // that cannot be drawn has no address to serve anything at.
            if shot(where_, manifest).is_some() {
                info.screenshot = format!(
                    "{}/themes/{}/screenshot",
                    api::PREFIX,
                    crate::url::path_escape(name)
                );
            }
            manifest.localized(word_pack(where_, name, language).as_ref())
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
fn active(installed: &[Installed], name: &str, builtin: bool, chosen: &str) -> bool {
    name == chosen
        && (builtin
            || !installed
                .iter()
                .any(|other| other.builtin && other.name == name))
}

/// The theme's picture of itself, as a name inside the theme, in whichever place
/// its files are.
fn shot(where_: &Where<'_>, manifest: &theme::Manifest) -> Option<String> {
    match where_ {
        Where::Builtin => theme::screenshot_path(None, manifest),
        Where::Dir(dir) => theme::screenshot_path(Some(dir), manifest),
        Where::Files(files) => theme::screenshot_in(files, manifest),
    }
}

/// Where a theme's files are, or `None` when they are in the binary.
fn dir_of(project: &Project, one: &Installed) -> Option<std::path::PathBuf> {
    match one.builtin {
        true => None,
        false => Some(project.root.join(theme::DIR).join(&one.name)),
    }
}

/// The words a theme speaks for one language, if it speaks it.
///
/// A package that is not on disk yet speaks through the same reader, over the
/// files it arrived as: a theme whose pack this build cannot read is one it
/// cannot describe, and it says so before it is written rather than after.
fn word_pack(where_: &Where<'_>, name: &str, language: &str) -> Option<packs::Words> {
    let all = match where_ {
        Where::Builtin => packs::builtin(crate::render::theme::FILES),
        Where::Dir(dir) => packs::load(dir, &format!("theme {name}")).ok()?,
        Where::Files(files) => packs::check(files, &format!("theme {name}")).ok()?,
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
            active(&installed, &rows[0].name, true, &project.config.theme.name),
            "the name means the one in the binary"
        );
        assert!(
            !active(&installed, &rows[1].name, false, &project.config.theme.name),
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
