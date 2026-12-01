//! The files an item keeps beside it.
//!
//! Two reads and a write: `GET` lists what is there, `POST` puts one file
//! there and answers with the two addresses an author needs -- where the bytes
//! live in the repository, and what belongs in the markdown.
//!
//! A read, and the first one that looks at the content directory rather than at
//! the index. The studio asks for it as soon as an item is open, so it is the
//! third thing a page of the editor waits on.

use std::path::Path;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};

use kite_site::bundle;
use kite_site::paths;
use kite_site::scan::BUNDLE_INDEX;

use crate::api;
use crate::contents::{self, State};
use crate::project::Project;
use crate::wire;

/// How large one uploaded file may be, in bytes.
///
/// The same bound as the Go side's `maxUpload`: large enough for a photo a
/// camera produced, small enough that holding one in memory while it is stored
/// costs nothing worth spilling to disk for.
const MAX_UPLOAD: usize = 32 << 20;

/// Where a project keeps the files that belong to no one item, such as a logo
/// a theme setting names. `static/` is published at the root of the site.
const UPLOADS: &str = "static/uploads";

/// How far the search for an unused name goes, so that a folder which somehow
/// cannot accept one fails loudly rather than spinning.
const MAX_FREE_NAMES: usize = 1000;

/// What an author may drop into a bundle.
///
/// A bundle sits inside the content directory and is published beside the page,
/// so an upload is a file served from the site's own origin. An open list would
/// make the studio a place to host anything at all.
const ALLOWED: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico", ".mp4", ".webm", ".mp3",
    ".m4a", ".ogg", ".pdf", ".txt", ".csv", ".json", ".woff", ".woff2",
];

/// The files an item keeps, as a build would publish them.
pub async fn list(state: &State, id: &str) -> Response {
    let row = match contents::row_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
    };
    let project = state.project().await;

    let mut out = wire::MediaList {
        bundle: false,
        items: Vec::new(),
    };
    // A kind the project no longer declares keeps nothing: the item is still in
    // the index, and its files are still on disk, but nothing says where they
    // are meant to be published, so nothing is claimed about them.
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == row.kind) else {
        return answer(out);
    };
    let Some(dir) = paths::media_dir(kind, &row.locator) else {
        return answer(out);
    };
    out.bundle = true;
    let files = match bundle::files(&project.root, &dir) {
        Ok(files) => files,
        Err(err) => return contents::internal(err.into()),
    };

    let page = project.resolver.for_item(&row.kind, &row.slug, &row.locale);
    for file in files {
        let name = file.name;
        out.items.push(wire::Media {
            url: join(&page, &name),
            media_type: bundle::type_of(&name),
            path: file.path,
            link: name.clone(),
            name,
            size: file.size,
            location_removed: false,
        });
    }
    answer(out)
}

fn answer(list: wire::MediaList) -> Response {
    match api::succeed(&list) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A file sent to one item, stored beside it or among the site's own.
pub async fn upload(state: &State, headers: &HeaderMap, id: &str, body: Body) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let owner = match contents::row_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
    };
    store(state, headers, Some(owner), body).await
}

/// A file sent to the site itself: a logo a theme names, and anything else
/// that belongs to no one item.
pub async fn upload_site(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    store(state, headers, None, body).await
}

/// A new version of a file an item already keeps, put where the old one is so
/// that every link to it still reaches it.
///
/// The name is the file's path within the bundle, so a replacement in a folder
/// stays in that folder, and the uploaded file is asked for nothing but its
/// bytes: what the client called the new version is not where it goes. That is
/// also why the name has to be one the item already keeps: a replacement that
/// could add a file would be an upload under another name, with links to a URL
/// the studio never drew.
pub async fn replace(
    state: &State,
    headers: &HeaderMap,
    id: &str,
    name: &str,
    body: Body,
) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let owner = match contents::row_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
    };
    let project = state.project().await;
    let dir = bundle_of(&project, &owner);
    // The file has to be there before its bytes are read: a replacement that
    // stored a file and then refused would answer 404 over a bundle it had
    // just changed. A single file item keeps nothing of its own, and lists
    // nothing.
    let files = match dir.is_empty() {
        true => Vec::new(),
        false => match bundle::files(&project.root, &dir) {
            Ok(files) => files,
            Err(err) => return contents::internal(err.into()),
        },
    };
    let Some(old) = files.into_iter().find(|file| file.name == name) else {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("this item keeps no file called {name}"),
        );
    };

    let got = match receive(headers, body).await {
        Ok(got) => got,
        Err(refusal) => return *refusal,
    };
    // The name stays, and with it what a browser takes the file for.
    if !same_kind(&got.name, name) {
        return api::fail_field(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_request",
            "file",
            &format!(
                "a file is replaced by one of its own kind: {}",
                bundle::extension(name)
            ),
        );
    }

    let target = format!("{dir}/{name}");
    if let Err(err) = crate::settings::write_atomically(&project.root, &target, &got.data) {
        return contents::internal(err.into());
    }

    // The file keeps its place, so the answer is the listing's own description
    // of it with the size the new bytes have.
    let mut media = wire::Media {
        name: name.to_owned(),
        path: old.path,
        url: String::new(),
        link: name.to_owned(),
        size: got.data.len() as u64,
        media_type: bundle::type_of(name),
        location_removed: got.located,
    };
    let page = project
        .resolver
        .for_item(&owner.kind, &owner.slug, &owner.locale);
    media.url = join(&page, name);
    match api::succeed_with(StatusCode::OK, &media) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A file taken out of an item's bundle, named by its path within it.
///
/// A file that is not there is not an error: the caller asked for it to be gone,
/// and it is.
pub async fn remove(state: &State, id: &str, name: &str) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    // The item is the first question, because a name says nothing about an item
    // nobody has. It is the store that is asked here, as Go's delete asks the
    // store rather than the reader: the sentence a missing owner is given names
    // it as one.
    let owner = match owner_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
    };
    let project = state.project().await;
    let dir = bundle_of(&project, &owner);
    // Nothing is kept beside a single file item, so nothing is removed from one:
    // what is dropped on it goes among the site's own files, and a delete here
    // names a bundle it does not have.
    if dir.is_empty() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let target = match within(&project.root, &dir, name) {
        Ok(target) => target,
        Err(refusal) => return *refusal,
    };
    // A file that is already gone is the same as one just removed. Anything
    // else is the store refusing, which is what it says.
    match std::fs::remove_file(project.root.join(&target)) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return contents::internal(anyhow::anyhow!("file store: remove {target}: {err}"));
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

/// The item a delete names, answered as the store answers one: an id it does
/// not know is missing as a media owner rather than as an item.
///
/// A replacement asks the reader instead, and says `content: not found: <id>`;
/// the two sentences are Go's on either side, so both are kept.
async fn owner_of(state: &State, id: &str) -> Result<crate::db::Row, Box<Response>> {
    match state.index.get(id).await {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(Box::new(api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("content: not found: media owner {id}"),
        ))),
        Err(err) => Err(Box::new(contents::internal(err))),
    }
}

/// The directory an item's own files live in, which is empty for an item kept
/// as a single file or of a kind the project no longer declares.
fn bundle_of(project: &Project, owner: &crate::db::Row) -> String {
    project
        .kinds
        .iter()
        .find(|kind| kind.kind == owner.kind)
        .and_then(|kind| paths::media_dir(kind, &owner.locator))
        .unwrap_or_default()
}

/// Where a file named by its path within a bundle lies, as Go's `bundleFile`
/// decides it: a slash separated path that stays inside the bundle, passes
/// through no hidden folder and no folder another item keeps its bundle in, and
/// names no source.
fn within(root: &Path, dir: &str, name: &str) -> Result<String, Box<Response>> {
    let clean = clean_path(&name.replace('\\', "/"));
    let invalid = || {
        Box::new(api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &format!("content: invalid: media name {name:?}"),
        ))
    };
    // What Go's `fs.ValidPath` refuses, after `path.Clean` has been through it:
    // a rooted path, the root itself, and one that climbs out of where it starts.
    // A `.` element and a doubled slash clean away, so they arrive as a path that
    // is fine.
    if !valid(&clean) || paths::is_markdown(&clean) {
        return Err(invalid());
    }
    let parts: Vec<&str> = clean.split('/').collect();
    for (at, part) in parts.iter().enumerate() {
        if part.starts_with('.') {
            return Err(invalid());
        }
        if at < parts.len() - 1 {
            // A folder holding another item's source is another item's bundle,
            // and its files are that item's own.
            let folder = format!("{dir}/{}", parts[..=at].join("/"));
            if root.join(&folder).join(BUNDLE_INDEX).is_file() {
                return Err(Box::new(api::fail(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    &format!("content: invalid: {folder} is another item's bundle"),
                )));
            }
        }
    }
    Ok(format!("{dir}/{clean}"))
}

/// Whether a cleaned path is one a file system may be asked for, as Go's
/// `fs.ValidPath` decides it.
fn valid(path: &str) -> bool {
    path != "." && path != "/" && path != ".." && !path.starts_with('/') && !path.starts_with("../")
}

/// A path cleaned the way Go's `path.Clean` cleans one.
///
/// A name that arrives from a client is not a name taken from a walk, so it may
/// hold `.` segments, doubled slashes and `..`: what they are removed for is to
/// find out where the path really leads before anything is done about it.
fn clean_path(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    match (rooted, parts.is_empty()) {
        (true, true) => "/".to_owned(),
        (true, false) => format!("/{}", parts.join("/")),
        (false, true) => ".".to_owned(),
        (false, false) => parts.join("/"),
    }
}

/// Whether two names are of one kind of file, as `photo.jpg` and `photo.jpeg`
/// are.
///
/// The extensions are folded first, because a picture renamed with a capital is
/// the same kind of picture. Two extensions that differ are still one kind when
/// a browser calls them one type, which is how a `.jpg` may be replaced by a
/// `.jpeg`; an extension nobody knows a type for is only its own kind.
fn same_kind(a: &str, b: &str) -> bool {
    let x = bundle::extension(a).to_lowercase();
    let y = bundle::extension(b).to_lowercase();
    if x == y {
        return true;
    }
    let known = bundle::type_of(&x);
    !known.is_empty() && known == bundle::type_of(&y)
}

/// The one refusal every write starts with, said the same way by each of them.
fn read_only(state: &State) -> Option<Response> {
    (!state.writable).then(|| {
        api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        )
    })
}

/// A file a request carries, as it is to be stored.
struct Received {
    name: String,
    data: Vec<u8>,
    /// Whether the photo named where it was taken, and that was taken out.
    ///
    /// Never set here yet: taking a place out of a photo is the Go side's
    /// `internal/render/img`, which is not ported, so what is uploaded keeps
    /// whatever the camera wrote into it. A photo of a real place is published
    /// with its coordinates, which is a difference that has to go before this
    /// can be the only server a site has.
    located: bool,
}

/// Reads the file a request carries, refusing a kind the site does not host and
/// one too large.
///
/// The whole file is held in memory: a bundle holds a photo or a font, not a
/// video, and 32 MiB of either is a few million bytes of a write that is about
/// to be atomic anyway.
async fn receive(headers: &HeaderMap, body: Body) -> Result<Received, Box<Response>> {
    // The dispatcher has taken the request apart, so the multipart reader is
    // handed one put back together: it reads the boundary from the headers and
    // the parts from the body, and cares about nothing else the request held.
    let mut request = Request::new(body);
    *request.headers_mut() = headers.clone();
    // The reader's own bound is 2 MB, which is a limit on a request that has
    // nothing to do with what a bundle may hold; the size is bounded below.
    // The bound that matters is set on the *request*, under the extension key
    // the extractor reads -- `DefaultBodyLimit` itself is only the layer that
    // writes it.
    DefaultBodyLimit::disable().apply(&mut request);
    let mut multipart = Multipart::from_request(request, &())
        .await
        .map_err(|_| missing_file())?;

    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => return Err(Box::new(missing_file())),
            Err(err) => return Err(Box::new(contents::internal(err.into()))),
        };
        // A part without a name is a value, not a file, which is what the Go
        // side's `FormFile` says too.
        let Some(sent) = field.file_name().map(str::to_owned) else {
            continue;
        };
        let name = base_name(&sent);
        let ext = bundle::extension(&name).to_lowercase();
        if !ALLOWED.contains(&ext.as_str()) {
            return Err(Box::new(api::fail_field(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "invalid_request",
                "file",
                &format!("this kind of file cannot be uploaded: {ext}"),
            )));
        }
        let mut data: Vec<u8> = Vec::new();
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    if data.len() + chunk.len() > MAX_UPLOAD {
                        return Err(Box::new(api::fail(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "invalid_request",
                            "the file is too large",
                        )));
                    }
                    data.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(err) => return Err(Box::new(contents::internal(err.into()))),
            }
        }
        return Ok(Received {
            name,
            data,
            located: false,
        });
    }
}

/// The refusal for a request that carries no file at all.
fn missing_file() -> Response {
    api::fail_field(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        "file",
        "send the file as multipart form data under the name \"file\"",
    )
}

/// Stores a received file and reports the two addresses that reach it.
async fn store(
    state: &State,
    headers: &HeaderMap,
    owner: Option<crate::db::Row>,
    body: Body,
) -> Response {
    let got = match receive(headers, body).await {
        Ok(got) => got,
        Err(refusal) => return *refusal,
    };
    let project = state.project().await;
    // A bundle keeps its files beside the page; a single file has no folder of
    // its own, so what is dropped on it goes among the site's own.
    let dir = match &owner {
        Some(row) => project
            .kinds
            .iter()
            .find(|kind| kind.kind == row.kind)
            .and_then(|kind| paths::media_dir(kind, &row.locator))
            .unwrap_or_else(|| UPLOADS.to_owned()),
        None => UPLOADS.to_owned(),
    };
    let target = match free_name(&project.root, &dir, &got.name) {
        Ok(target) => target,
        Err(err) => return contents::internal(err),
    };
    if let Err(err) = crate::settings::write_atomically(&project.root, &target, &got.data) {
        return contents::internal(err.into());
    }

    // The store may have chosen another name rather than replace a file, so
    // the link is built from what was actually written.
    let name = base_name(&target);
    let mut media = wire::Media {
        name: name.clone(),
        path: target.clone(),
        url: String::new(),
        link: String::new(),
        size: got.data.len() as u64,
        media_type: bundle::type_of(&name),
        location_removed: got.located,
    };
    match target.strip_prefix("static/") {
        // `static/` is published at the root of the site, so a file of the
        // site's own, or of an item kept as a single file, is named by its path
        // there.
        Some(site) => {
            media.link = format!("/{site}");
            media.url = project.resolver.rel(&media.link);
        }
        // A bundle publishes its files beside the page, so the markdown links
        // them by name alone; that is what keeps the source readable in an
        // editor and on GitHub.
        None => match &owner {
            Some(row) => {
                media.link = name.clone();
                let page = project.resolver.for_item(&row.kind, &row.slug, &row.locale);
                media.url = join(&page, &name);
            }
            // Nothing but a site's own files land outside `static/`.
            None => {
                return contents::internal(anyhow::anyhow!(
                    "media stored outside static/ with no owner: {target}"
                ));
            }
        },
    }
    match api::succeed_with(StatusCode::CREATED, &media) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A name no file in `dir` holds yet, as Go's `firstFree` finds one: the name
/// itself, then the name and a number.
fn free_name(root: &Path, dir: &str, name: &str) -> Result<String, anyhow::Error> {
    let ext = bundle::extension(name);
    let base = name.strip_suffix(&ext).unwrap_or(name);
    if base.is_empty() || name == "." {
        anyhow::bail!("file store: invalid media name {name:?}");
    }
    for attempt in 0..MAX_FREE_NAMES {
        let candidate = if attempt == 0 {
            base.to_owned()
        } else {
            format!("{base}-{}", attempt + 1)
        };
        let target = format!("{dir}/{candidate}{ext}");
        match std::fs::metadata(root.join(&target)) {
            Ok(_) => continue,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(target),
            Err(err) => return Err(err.into()),
        }
    }
    anyhow::bail!("file store: no free name for {base:?}")
}

/// The last element of a path written the way a browser or a camera writes one.
fn base_name(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    if normalized.is_empty() {
        return ".".to_owned();
    }
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_owned();
    }
    match trimmed.rsplit_once('/') {
        Some((_, last)) => last.to_owned(),
        None => trimmed.to_owned(),
    }
}

/// A URL with a file's name on the end of it.
///
/// The Go side uses `path.Join`, which cleans what it is given; so does this,
/// as far as a name can need it: a name comes from a walk of a directory, so it
/// holds no empty segment and no `.` or `..`, but the cleaning is here rather
/// than assumed away, because a URL is not the place to find out otherwise.
fn join(base: &str, name: &str) -> String {
    let rooted = base.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(name.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    match (rooted, parts.is_empty()) {
        (_, true) => ".".to_owned(),
        (true, false) => format!("/{}", parts.join("/")),
        (false, false) => parts.join("/"),
    }
}

#[cfg(test)]
mod tests {
    use super::{base_name, free_name, join};

    #[test]
    fn a_link_is_the_page_and_the_files_name() {
        assert_eq!(join("/posts/one/", "a.png"), "/posts/one/a.png");
        assert_eq!(
            join("/posts/one/", "nested/b.pdf"),
            "/posts/one/nested/b.pdf"
        );
        assert_eq!(join("/blog/posts/one/", "a.png"), "/blog/posts/one/a.png");
        assert_eq!(join("/", "a.png"), "/a.png");
        assert_eq!(join("/posts/one", "a.png"), "/posts/one/a.png");
        // What Go's path.Join cleans, and so does this.
        assert_eq!(join("/posts//one/", "./a.png"), "/posts/one/a.png");
    }

    #[test]
    fn a_name_is_the_last_element_the_client_sent() {
        assert_eq!(base_name("photo.png"), "photo.png");
        // A browser on Windows sends the whole path, backslashes and all, and a
        // name taken from it would otherwise name a folder that does not exist.
        assert_eq!(base_name("C:\\Users\\me\\photo.png"), "photo.png");
        assert_eq!(base_name("/tmp/photo.png"), "photo.png");
        assert_eq!(base_name("a/b/"), "b");
        // Go's path.Base answers `.` for nothing and `/` for a root, and this is
        // the same function: a name is compared against those two later.
        assert_eq!(base_name(""), ".");
        assert_eq!(base_name("/"), "/");
    }

    #[test]
    fn a_name_already_taken_takes_the_next_one() {
        let project = tempfile::tempdir().expect("a directory to write into");
        let root = project.path();
        std::fs::create_dir_all(root.join("static/uploads")).expect("the uploads folder");

        // Nothing there yet: the name stands.
        assert_eq!(
            free_name(root, "static/uploads", "a.png").expect("a free name"),
            "static/uploads/a.png"
        );
        std::fs::write(root.join("static/uploads/a.png"), b"one").expect("the first file");
        assert_eq!(
            free_name(root, "static/uploads", "a.png").expect("a free name"),
            "static/uploads/a-2.png"
        );
        std::fs::write(root.join("static/uploads/a-2.png"), b"two").expect("the second file");
        assert_eq!(
            free_name(root, "static/uploads", "a.png").expect("a free name"),
            "static/uploads/a-3.png"
        );

        // The number goes before the extension, not after it, so that a browser
        // still knows what the file is.
        assert_eq!(
            free_name(root, "static/uploads", "archive.tar.gz").expect("a free name"),
            "static/uploads/archive.tar.gz"
        );
        std::fs::write(root.join("static/uploads/archive.tar.gz"), b"three")
            .expect("the third file");
        assert_eq!(
            free_name(root, "static/uploads", "archive.tar.gz").expect("a free name"),
            "static/uploads/archive.tar-2.gz"
        );
    }
}
