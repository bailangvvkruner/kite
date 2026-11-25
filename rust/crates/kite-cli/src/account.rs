//! What the studio knows about the person using it, and how they sign in.
//!
//! The read half is the menu the studio draws in its corner: who is signed in,
//! whether they may change that, and how they are shown. The write half is the
//! form behind it, which is the only place in the API where a password is
//! checked and a cookie is handed out.
//!
//! Everything here is stored beside the account, under `.kite/secrets`, and for
//! the same reason: a name and a picture are the author's, not the site's, and a
//! build on another machine must not be able to read them.

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use sha2::{Digest as _, Sha256};

use crate::api;
use crate::auth::{self, Account, Refused, SignIn, Source};
use crate::contents::State;
use crate::wire;

/// How the person using the studio is shown in it, as it is stored.
///
/// The version is what makes a later format recognizable rather than guessed at,
/// exactly as it is for the account file beside it.
const PROFILE_FILE: &str = ".kite/secrets/profile.json";

/// The picture shown beside the name.
const AVATAR_FILE: &str = ".kite/secrets/avatar";

/// The largest picture that can be stored.
///
/// The studio shrinks one before sending it, so this leaves room for a picture
/// sent some other way rather than being the size of an ordinary one.
const MAX_AVATAR_SIZE: usize = 1 << 20;

/// The longest name shown in the studio's narrowest places.
const MAX_NAME_LENGTH: usize = 64;

/// The longest address an SMTP conversation can carry.
const MAX_EMAIL_LENGTH: usize = 254;

/// `GET /api/v1/account`.
pub async fn get(state: &State, headers: &HeaderMap) -> Response {
    let info = describe(state, headers, None);
    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// The answer, for the caller whose cookie is in `headers`.
///
/// `issued` is the session to describe instead of the one the request carries,
/// for a change that has just handed out a new cookie: the caller is signed in
/// to something the request it is holding predates.
fn describe(
    state: &State,
    headers: &HeaderMap,
    issued: Option<&auth::Session>,
) -> wire::AccountInfo {
    let writable = state.writable;
    let account = state.guard.current();
    let account = account.as_deref();

    let mut info = wire::AccountInfo {
        protected: account.is_some(),
        user: String::new(),
        source: String::new(),
        editable: false,
        removable: false,
        // The keeper exists wherever the admin does, and a picture can only be
        // stored where the project can be written to.
        profile_editable: writable,
        min_password_length: crate::auth::MIN_PASSWORD_LENGTH,
        profile: profile_of(state),
        avatar: avatar_of(state).unwrap_or_default(),
        session: None,
    };
    info.editable = info.profile_editable;
    if let Some(account) = account {
        info.user = account.user().to_owned();
        match account.source() {
            Source::File => info.source = "file".to_owned(),
            Source::Environment => {
                info.source = "environment".to_owned();
                // A deployment's account is changed where it is set, so the form
                // that would change it here is not drawn.
                info.editable = false;
            }
        }
        // A password can only be taken away on a machine nothing else reaches,
        // which is the same rule that decides whether one is needed at all.
        info.removable = info.editable && state.may_open;
    }

    info.session = match issued {
        Some(session) => Some(wire::AccountSession {
            expires_at: wire::instant(session.expires),
            remembered: session.remember,
        }),
        None => session_of(headers, account),
    };
    info
}

/// How the person is shown, and nothing rather than a broken menu when the file
/// cannot be read: saving a profile writes it afresh, and a studio that would not
/// start over a name would be a worse trade.
fn profile_of(state: &State) -> wire::Profile {
    match load_profile(state.live.root()) {
        Ok(profile) => profile,
        Err(err) => {
            eprintln!("read profile: {err}");
            wire::Profile::default()
        }
    }
}

/// The address of the picture, named by its content, or nothing when there is
/// none. A picture that will not load is reported and left out for the same
/// reason a profile is.
fn avatar_of(state: &State) -> Option<String> {
    match load_avatar(state.live.root()) {
        Ok(Some((data, _))) => Some(format!(
            "{}/account/avatar?v={}",
            api::PREFIX,
            version(&data)
        )),
        Ok(None) => None,
        Err(err) => {
            if !is_missing(&err) {
                eprintln!("read avatar: {err}");
            }
            None
        }
    }
}

/// The caller's own session, absent when they have none or when the studio asks
/// for no password: a session on an open studio would describe nothing.
fn session_of(headers: &HeaderMap, account: Option<&Account>) -> Option<wire::AccountSession> {
    let account = account?;
    let token = cookie(headers, crate::auth::COOKIE_NAME)?;
    let session = account.session(token, crate::auth::now())?;
    Some(wire::AccountSession {
        expires_at: wire::instant(session.expires),
        remembered: session.remember,
    })
}

/// The value of a cookie, if the request carries one by that name.
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    crate::auth::cookie(headers, name)
}

/// The profile a project stores, or an empty one when it never stored any.
fn load_profile(root: &Path) -> anyhow::Result<wire::Profile> {
    let data = match std::fs::read(root.join(PROFILE_FILE)) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(wire::Profile::default());
        }
        Err(err) => return Err(err.into()),
    };

    let stored: Stored = serde_json::from_slice(&data)
        .map_err(|err| anyhow::anyhow!("auth: parse {PROFILE_FILE}: {err}"))?;
    if stored.version != 1 {
        anyhow::bail!("auth: {PROFILE_FILE} was written by a later version of kite");
    }
    Ok(wire::Profile {
        name: stored.name,
        email: stored.email,
    })
}

/// The profile file as it is written: the Go side's field order, its two
/// optional values left out when empty, and the moment it was written.
///
/// It is one struct for reading and writing because the file is meant to be read
/// by either implementation: a profile saved by one is read by the other, and a
/// field one of them does not know about is left for the one that does.
#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    version: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    email: String,
    #[serde(default)]
    updated_at: String,
}

/// Why a profile was not stored.
///
/// A value a client can correct is named with the field it came from, so the
/// form that sent it can point at the input rather than at the whole studio.
#[derive(Debug)]
enum Refusal {
    Field(&'static str, String),
    Broken(anyhow::Error),
}

/// Stores a name and an address, trimmed, and says what is wrong with them
/// before anything is written.
///
/// The file sits beside the account rather than in the repository: a name is not
/// something a build should read, and two builds of one commit would then differ
/// if it were.
fn save_profile(root: &Path, profile: &wire::Profile) -> Result<(), Refusal> {
    let name = profile.name.trim();
    let email = profile.email.trim();

    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(Refusal::Field(
            "name",
            format!("a name can have at most {MAX_NAME_LENGTH} characters"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(Refusal::Field(
            "name",
            "a name cannot hold control characters".to_owned(),
        ));
    }
    if !email.is_empty() && !well_formed_email(email) {
        return Err(Refusal::Field(
            "email",
            "this is not an email address".to_owned(),
        ));
    }

    let stored = Stored {
        version: 1,
        name: name.to_owned(),
        email: email.to_owned(),
        updated_at: crate::auth::stamp(),
    };
    let mut data = serde_json::to_vec_pretty(&stored)
        .map(|json| crate::wire::go_escape(&json))
        .map_err(|err| Refusal::Broken(err.into()))?;
    data.push(b'\n');
    crate::auth::write_private(root, PROFILE_FILE, &data).map_err(|err| Refusal::Broken(err.into()))
}

/// Whether an address is one, as Go's `net/mail` reads one.
///
/// The profile already has a name, so a display name in the address would be a
/// second one: only a bare address is accepted, which is also the only spelled
/// form whose parsed value is the string that was typed.
fn well_formed_email(text: &str) -> bool {
    if text.len() > MAX_EMAIL_LENGTH {
        return false;
    }
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    // A quoted local part parses but comes back without its quotes, so it is
    // never the address that was typed: this takes the bare form only.
    is_dot_atom(local) && (is_dot_atom(domain) || is_domain_literal(domain))
}

/// One unquoted part of an address: non-empty, dotted only between characters.
fn is_dot_atom(text: &str) -> bool {
    if text.is_empty() || text.starts_with('.') || text.ends_with('.') || text.contains("..") {
        return false;
    }
    text.chars().all(is_atom_char)
}

/// The characters an unquoted part may be made of: printable ASCII that is not a
/// separator, and anything outside ASCII, which RFC 6532 allows in UTF-8
/// addresses.
fn is_atom_char(c: char) -> bool {
    matches!(c,
        '.' | '-' | '_' | '+' | '!' | '#' | '$' | '%' | '&' | '\'' | '*' | '/'
        | '=' | '?' | '^' | '`' | '{' | '|' | '}' | '~' | '0'..='9' | 'a'..='z' | 'A'..='Z')
        || !c.is_ascii()
}

/// A domain that names an address instead of a name: `[1.2.3.4]`, or the IPv6
/// form, which has to say so.
fn is_domain_literal(text: &str) -> bool {
    let Some(inner) = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    if inner.is_empty() || inner.chars().any(|c| matches!(c, '[' | ']' | '\\')) {
        return false;
    }
    match inner.strip_prefix("IPv6:") {
        Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
        None => inner.parse::<std::net::Ipv4Addr>().is_ok(),
    }
}

/// The stored picture and the media type it is served as, or nothing when none
/// was chosen.
///
/// The type is read from the bytes rather than taken from a file name, because
/// it is what the picture will be served as: only this program writes the file,
/// and it checked the type when it did, so anything else in that place is not
/// served under a type it was never checked against.
fn load_avatar(root: &Path) -> anyhow::Result<Option<(Vec<u8>, &'static str)>> {
    let data = match std::fs::read(root.join(AVATAR_FILE)) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    match picture_type(&data) {
        Some(kind) => Ok(Some((data, kind))),
        None => anyhow::bail!("auth: {AVATAR_FILE} is not a picture this can show"),
    }
}

/// The media type of a picture, as `http.DetectContentType` names the four a
/// browser shows in an `img` element without running anything.
///
/// SVG is not one of them: it can carry script, and a picture that runs
/// something is not a picture. A file that is none of the four has no type here,
/// which is how the caller learns it is not one.
fn picture_type(data: &[u8]) -> Option<&'static str> {
    // PNG: an eight byte signature.
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    // JPEG: a start-of-image marker, which Go's sniffer reads as three bytes
    // and does not require to be followed by anything in particular.
    if data.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    // GIF: either version of a format that names itself in its first six bytes.
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    // WebP: a RIFF container whose form type is WEBP. The four bytes between are
    // the length, which Go does not check either.
    if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// A picture named by what it holds, so that a browser holding an old one under
/// an address that never changes would be holding the wrong one.
///
/// Twelve hex characters of the digest: enough that two pictures of one author
/// do not collide, short enough to stay out of the way of a URL.
fn version(data: &[u8]) -> String {
    let sum = Sha256::digest(data);
    sum[..6].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether an error is the one a missing file reports, which is not worth
/// reporting at all.
fn is_missing(err: &anyhow::Error) -> bool {
    err.downcast_ref::<std::io::Error>()
        .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// `GET /api/v1/account/avatar`.
///
/// The bytes, under the type the bytes are, and under an address that names
/// them: what a browser keeps under it is never out of date, so it may keep it
/// for as long as it likes -- privately, because it is somebody's picture.
///
/// The answer is the one `http.ServeContent` gives, which is what the Go side
/// hands the bytes to: a caller who already holds the name of this picture is
/// told so instead of being sent it again, and a caller who asks for part of it
/// gets that part.
pub async fn avatar(state: &State, headers: &HeaderMap) -> Response {
    let loaded = load_avatar(state.live.root());
    let (data, kind) = match loaded {
        Ok(Some(picture)) => picture,
        Ok(None) => {
            return api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                "no picture has been chosen",
            );
        }
        Err(err) if is_missing(&err) => {
            return api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                "no picture has been chosen",
            );
        }
        Err(err) => {
            // What and where the file is stays in the log: it may name a path on
            // the machine this runs on.
            eprintln!("read avatar: {err}");
            return internal();
        }
    };

    let size = data.len();
    let etag = format!("\"{}\"", version(&data));
    let mut response = pictured(&etag, kind);

    // A caller that demands a name this picture does not have is told what it
    // has is not that, before anything about ranges is considered.
    if let Some(asked) = text(headers, "if-match")
        && !etag_matches(asked, &etag, false)
    {
        *response.status_mut() = StatusCode::PRECONDITION_FAILED;
        return response;
    }
    // And one that already holds this name is holding this picture, so there is
    // nothing to send: only what describes the name is left in the answer.
    if let Some(asked) = text(headers, "if-none-match")
        && etag_matches(asked, &etag, true)
    {
        response.headers_mut().remove(header::CONTENT_TYPE);
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        return response;
    }

    // A range is answered only while the caller's own range still names this
    // picture: a part of a picture that has since changed is not a part of the
    // one that replaced it.
    let range = text(headers, header::RANGE.as_str()).filter(|_| range_still_names(headers, &etag));
    match range.map(|range| wanted(range, size)) {
        Some(Err(RangeError::Malformed)) => unsatisfied(response, "invalid range", None),
        Some(Err(RangeError::NotOverlapping)) => {
            unsatisfied(response, "invalid range: failed to overlap", Some(size))
        }
        Some(Ok(Some(one))) => {
            let mut response = response;
            let answered = &data[one.start..one.start + one.length];
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                byte_range(&format!(
                    "bytes {}-{}/{size}",
                    one.start,
                    one.start + one.length - 1
                )),
            );
            response
                .headers_mut()
                .insert(header::ACCEPT_RANGES, byte_range("bytes"));
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, byte_range(&one.length.to_string()));
            *response.status_mut() = StatusCode::PARTIAL_CONTENT;
            *response.body_mut() = Body::from(answered.to_vec());
            response
        }
        // No range, or more than one: the whole picture, which is what a browser
        // drawing it needs and what Go answers a range it will not splice.
        _ => {
            let mut response = response;
            response
                .headers_mut()
                .insert(header::ACCEPT_RANGES, byte_range("bytes"));
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, byte_range(&size.to_string()));
            *response.body_mut() = Body::from(data);
            response
        }
    }
}

/// `PUT /api/v1/account/profile`.
///
/// Changes how the person using the studio is shown in it. A studio with no
/// password is still used by somebody, so a profile is stored beside the account
/// rather than in it.
pub async fn put_profile(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return readonly();
    }
    let asked: wire::Profile = match api::read(body).await {
        Ok(asked) => asked,
        Err(response) => return *response,
    };
    if let Err(refused) = save_profile(state.live.root(), &asked) {
        return match refused {
            Refusal::Field(field, message) => {
                api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", field, &message)
            }
            Refusal::Broken(err) => {
                eprintln!("save profile: {err}");
                internal()
            }
        };
    }
    // The answer is the menu as it now stands, the same one a read gives.
    match api::succeed(&describe(state, headers, None)) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// `PUT /api/v1/account/avatar`.
///
/// A picture is stored as the bytes it is, with its type read from those bytes
/// rather than from a file name: it is what the picture will be served as.
pub async fn upload_avatar(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return readonly();
    }
    let data = match crate::multipart::part(headers, body, "file", MAX_AVATAR_SIZE).await {
        Ok(data) => data,
        Err(crate::multipart::Why::TooLarge) => {
            return api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                "the picture is too large",
            );
        }
        // Everything else about a body is the caller's to correct, and it is one
        // input that failed: the form sent no picture under the name it had to.
        Err(crate::multipart::Why::NoPart) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "file",
                "send the picture as multipart form data under the name \"file\"",
            );
        }
    };
    if let Err(why) = save_avatar(state.live.root(), &data) {
        return api::fail_field(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_request",
            "file",
            &why,
        );
    }
    match api::succeed(&describe(state, headers, None)) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// `DELETE /api/v1/account/avatar`.
///
/// Goes back to initials. Taking away a picture that is not there is the state
/// that was asked for, not a failure.
pub async fn remove_avatar(state: &State, headers: &HeaderMap) -> Response {
    if !state.writable {
        return readonly();
    }
    if let Err(err) = take_avatar(state.live.root()) {
        eprintln!("remove avatar: {err}");
        return internal();
    }
    match api::succeed(&describe(state, headers, None)) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// Stores a picture, or says why it is not one this can show.
fn save_avatar(root: &Path, data: &[u8]) -> Result<&'static str, String> {
    if data.len() > MAX_AVATAR_SIZE {
        return Err(format!(
            "a picture can be at most {} KB",
            MAX_AVATAR_SIZE >> 10
        ));
    }
    let Some(kind) = picture_type(data) else {
        return Err("a picture has to be PNG, JPEG, GIF or WebP".to_owned());
    };
    crate::auth::write_private(root, AVATAR_FILE, data).map_err(|err| err.to_string())?;
    Ok(kind)
}

/// Takes away the stored picture.
fn take_avatar(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(root.join(AVATAR_FILE)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// The headers a picture is served under, before it is known what this caller
/// needs of it.
fn pictured(etag: &str, kind: &'static str) -> Response {
    let mut response = Response::new(Body::empty());
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static(kind),
    );
    headers.insert(
        header::HeaderName::from_static("x-content-type-options"),
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::HeaderName::from_static("content-security-policy"),
        axum::http::HeaderValue::from_static("default-src 'none'"),
    );
    if let Ok(value) = axum::http::HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response
}

/// A range that cannot be answered, in the words of the Go side that could not
/// answer it either: a developer is reading this, not a browser.
///
/// The headers that describe the picture are taken away first: they were meant
/// for an answer carrying the picture, and Go's `serveError` deletes them for
/// the same reason.
fn unsatisfied(mut response: Response, text: &str, size: Option<usize>) -> Response {
    for name in [header::ETAG, header::CACHE_CONTROL, header::CONTENT_LENGTH] {
        response.headers_mut().remove(name);
    }
    if let Some(size) = size {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            byte_range(&format!("bytes */{size}")),
        );
    }
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
    *response.body_mut() = Body::from(format!("{text}\n"));
    response
}

/// A header value built from text, for the headers whose value is not known when
/// the program is compiled.
fn byte_range(text: &str) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(text)
        .unwrap_or_else(|_| axum::http::HeaderValue::from_static(""))
}

/// The value of one request header, when it is text a header can carry.
fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// One range of a picture, as the request asked for it.
#[derive(Debug)]
/// A span of bytes a caller asked for.
pub(crate) struct Wanted {
    pub start: usize,
    pub length: usize,
}

/// Why a `Range` header asks for no range that can be answered.
#[derive(Debug)]
pub(crate) enum RangeError {
    /// The header is not a byte range at all.
    Malformed,
    /// It is one, and it names bytes this picture does not have.
    NotOverlapping,
}

/// The ranges a `Range` header asks for, read the way Go's `parseRange` reads
/// them.
///
/// A single range is answered. More than one is not spliced here: Go answers
/// those with a boundary it picks at random, and nothing a browser does asks for
/// two at once.
pub(crate) fn wanted(header: &str, size: usize) -> Result<Option<Wanted>, RangeError> {
    let Some(list) = header.strip_prefix("bytes=") else {
        return Err(RangeError::Malformed);
    };
    let mut wanted = None;
    let mut past_the_end = false;
    for one in list.split(',') {
        let one = one.trim();
        if one.is_empty() {
            continue;
        }
        let Some((start, end)) = one.split_once('-') else {
            return Err(RangeError::Malformed);
        };
        let (start, end) = (start.trim(), end.trim());
        let this = if start.is_empty() {
            // A suffix: the last `end` bytes, or all of them when there are
            // fewer than that.
            let length: usize = end.parse().map_err(|_| RangeError::Malformed)?;
            let length = length.min(size);
            Wanted {
                start: size - length,
                length,
            }
        } else {
            let first: usize = start.parse().map_err(|_| RangeError::Malformed)?;
            if first >= size {
                past_the_end = true;
                continue;
            }
            let length = if end.is_empty() {
                size - first
            } else {
                let last: usize = end.parse().map_err(|_| RangeError::Malformed)?;
                if first > last {
                    return Err(RangeError::Malformed);
                }
                last.min(size - 1) - first + 1
            };
            Wanted {
                start: first,
                length,
            }
        };
        if wanted.is_some() {
            // More than one range: the whole file is the answer.
            return Ok(None);
        }
        wanted = Some(this);
    }
    match wanted {
        Some(one) => Ok(Some(one)),
        None if past_the_end => Err(RangeError::NotOverlapping),
        None => Ok(None),
    }
}

/// Whether the caller's `If-Range` still names this picture.
///
/// A date is a name this server never gives a picture, so anything that is not
/// the address of the bytes that are here now is answered with all of them.
fn range_still_names(headers: &HeaderMap, etag: &str) -> bool {
    match text(headers, "if-range") {
        None => true,
        Some(asked) => match scan_etag(asked) {
            Some((tag, _)) => tag == etag,
            None => false,
        },
    }
}

/// Whether a list of names sent by a caller contains this one.
///
/// A weak name is the same picture as far as a cache is concerned but not as far
/// as a byte range is: the caller says which comparison it is making.
fn etag_matches(list: &str, etag: &str, weak: bool) -> bool {
    let mut rest = list;
    loop {
        rest = rest.trim();
        if rest.is_empty() {
            return false;
        }
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
            continue;
        }
        if rest.starts_with('*') {
            return true;
        }
        // A name that cannot be read stops the list rather than being skipped:
        // the rest of it is not a list of names any more.
        let Some((asked, after)) = scan_etag(rest) else {
            return false;
        };
        let written = asked.strip_prefix("W/").unwrap_or(asked);
        if written == etag && (weak || !asked.starts_with("W/")) {
            return true;
        }
        rest = after;
    }
}

/// A syntactically valid ETag at the start of `text`, and what follows it.
pub(crate) fn scan_etag(text: &str) -> Option<(&str, &str)> {
    let at = if text.starts_with("W/") { 2 } else { 0 };
    if !text[at..].starts_with('"') {
        return None;
    }
    for (i, c) in text[at..].char_indices().skip(1) {
        match c {
            '"' => return Some((&text[..at + i + 1], &text[at + i + 1..])),
            '!' | '#'..='~' => {}
            c if !c.is_ascii() => {}
            _ => return None,
        }
    }
    None
}

/// `PUT /api/v1/account/credentials`.
///
/// One route for two moments: the first password a studio gets, and every change
/// after it. They are told apart by whether there is an account, which is also
/// what decides whether there is anything to confirm a change against.
pub async fn put_credentials(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return readonly();
    }
    let change: Change = match api::read(body).await {
        Ok(change) => change,
        Err(response) => return *response,
    };
    let user = change.user.trim().to_owned();
    let guard = &state.guard;
    let root = state.live.root();

    let Some(current) = guard.current() else {
        // Nothing to confirm against: whoever reaches an open studio can already
        // do everything in it, and a server runs open only where nobody else
        // can reach it.
        let user = if user.is_empty() {
            "admin".to_owned()
        } else {
            user
        };
        if let Some(refused) = check(&user, &change.password, true) {
            return refused_account(refused);
        }
        let account = match auth::set_password(root, &user, &change.password) {
            Ok(account) => account,
            Err(refused) => return refused_account(refused),
        };
        if let Err(refused) = guard.adopt(account) {
            return refused_account(refused);
        }
        // The password was just set, so there is nothing to type again: the
        // author is signed in by having chosen it.
        return match guard.start() {
            Ok(issued) => described(state, headers, &issued),
            Err(why) => refused_sign_in(why),
        };
    };

    if current.source() != Source::File {
        return refused_account(Refused::Fixed);
    }
    // A name sent back unchanged is not a change, which is what lets a form
    // post it along with the new password without renaming anybody.
    let user = if user == current.user() {
        String::new()
    } else {
        user
    };
    if user.is_empty() && change.password.is_empty() {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "nothing to change: send a new user name, a new password, or both",
        );
    }
    // Checked before the password is confirmed, so that a typo in the new name
    // does not cost one of the attempts guessing is limited to.
    if let Some(refused) = check(&user, &change.password, false) {
        return refused_account(refused);
    }
    let confirmed = match confirm(guard, &change.current_password).await {
        Ok(confirmed) => confirmed,
        Err(response) => return *response,
    };
    let Some(session) = guard.session(headers) else {
        return internal();
    };
    let next = match confirmed.change(&user, &change.password) {
        Ok(next) => next,
        Err(refused) => return refused_account(refused),
    };
    // The file first: a server that failed to write it keeps checking the
    // account it had, which is still the one on disk.
    if let Err(refused) = next.save(root) {
        return refused_account(refused);
    }
    if let Err(refused) = guard.replace(&confirmed, Some(next)) {
        return refused_account(refused);
    }
    // Every other browser was signed out by the new hash. This one asked for the
    // change, so it is signed in again under the account that now exists.
    match guard.renew(&session) {
        Ok(issued) => described(state, headers, &issued),
        Err(why) => refused_sign_in(why),
    }
}

/// `DELETE /api/v1/account/credentials`.
///
/// Takes the password away and leaves the studio open, which is only offered on a
/// machine nothing else can reach.
pub async fn delete_credentials(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return readonly();
    }
    let change: Confirmation = match api::read(body).await {
        Ok(change) => change,
        Err(response) => return *response,
    };
    let guard = &state.guard;
    let Some(current) = guard.current() else {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "this studio has no password to remove",
        );
    };
    if current.source() != Source::File {
        return refused_account(Refused::Fixed);
    }
    if !state.may_open {
        return refused_account(Refused::Guarded);
    }
    let confirmed = match confirm(guard, &change.current_password).await {
        Ok(confirmed) => confirmed,
        Err(response) => return *response,
    };
    if let Err(refused) = auth::remove(state.live.root()) {
        return refused_account(refused);
    }
    if let Err(refused) = guard.replace(&confirmed, None) {
        return refused_account(refused);
    }
    // There is no session to describe any more: the studio answers without one.
    let info = describe(state, headers, None);
    match api::succeed(&info) {
        Ok(response) => with_cookie(response, &auth::cleared_cookie(auth::secure(headers))),
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// `DELETE /api/v1/account/sessions`.
///
/// Signs out every browser but the caller's, by giving the account a new secret:
/// the tokens already out there are signed with a key derived from it, so they
/// stop being sessions without a list to go and edit.
pub async fn end_sessions(state: &State, headers: &HeaderMap) -> Response {
    if !state.writable {
        return readonly();
    }
    let guard = &state.guard;
    let Some(current) = guard.current() else {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "this studio has no sessions: it asks for no password",
        );
    };
    if current.source() != Source::File {
        return refused_account(Refused::Fixed);
    }
    let Some(session) = guard.session(headers) else {
        return internal();
    };
    let next = current.rotated();
    if let Err(refused) = next.save(state.live.root()) {
        return refused_account(refused);
    }
    if let Err(refused) = guard.replace(&current, Some(next)) {
        return refused_account(refused);
    }
    match guard.renew(&session) {
        Ok(issued) => described(state, headers, &issued),
        Err(why) => refused_sign_in(why),
    }
}

/// A change to the account's credentials.
///
/// Every field is optional because the same body serves the first password and a
/// change of one: an empty password keeps the current one, and an empty name
/// keeps the account's.
#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Change {
    /// Confirms the change. Required whenever there is a password to confirm, and
    /// ignored while there is none.
    current_password: String,
    user: String,
    password: String,
}

/// The password confirming a change that has no other fields.
#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Confirmation {
    current_password: String,
}

/// A name or password that cannot be stored, checked before the current password
/// is, so that a typo in the new one does not cost an attempt.
fn check(user: &str, password: &str, required: bool) -> Option<Refused> {
    if !user.is_empty()
        && let Err(refused) = auth::check_user(user)
    {
        return Some(refused);
    }
    if (required || !password.is_empty())
        && let Err(refused) = auth::check_password(password)
    {
        return Some(refused);
    }
    None
}

/// Confirms the password of the account in use, or answers why it was not.
async fn confirm(guard: &auth::Guard, password: &str) -> Result<Arc<Account>, Box<Response>> {
    match guard.confirm(password).await {
        Ok(account) => Ok(account),
        Err(SignIn::Wrong) => Err(Box::new(api::fail_field(
            StatusCode::FORBIDDEN,
            "wrong_password",
            "current_password",
            "the current password is not right",
        ))),
        Err(why) => Err(Box::new(refused_sign_in(why))),
    }
}

/// The account as it now stands, and the cookie that keeps the caller signed in
/// to it.
fn described(state: &State, headers: &HeaderMap, issued: &auth::Issued) -> Response {
    let info = describe(state, headers, Some(&issued.session));
    match api::succeed(&info) {
        Ok(response) => with_cookie(response, &issued.cookie(auth::secure(headers))),
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// The same answer with a cookie set on it.
pub(crate) fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(value) = axum::http::HeaderValue::from_str(cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

/// Why a sign-in did not happen, in the API's words.
pub(crate) fn refused_sign_in(why: SignIn) -> Response {
    match why {
        SignIn::Later(wait) => {
            let retry = auth::seconds(wait);
            let mut response = api::fail(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                &format!("too many attempts; try again in {}", auth::spoken(wait)),
            );
            if let Ok(value) = axum::http::HeaderValue::from_str(&retry.to_string()) {
                response.headers_mut().insert("retry-after", value);
            }
            response
        }
        SignIn::Open => api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "this server has no account to sign in to",
        ),
        SignIn::Wrong => api::fail(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "incorrect user name or password",
        ),
        SignIn::Broken(refused) => refused_account(refused),
    }
}

/// Why a change was not made, in the API's words.
pub(crate) fn refused_account(refused: Refused) -> Response {
    match refused {
        Refused::Field { field, message } => {
            api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", field, &message)
        }
        Refused::Fixed => api::fail(
            StatusCode::CONFLICT,
            "account_fixed",
            Refused::Fixed.message(),
        ),
        Refused::Guarded => api::fail(
            StatusCode::CONFLICT,
            "password_required",
            Refused::Guarded.message(),
        ),
        Refused::Changed => api::fail(StatusCode::CONFLICT, "conflict", Refused::Changed.message()),
        Refused::Broken(why) => {
            eprintln!("account: {why}");
            internal()
        }
    }
}

/// A server that was started to be read from cannot store an account.
fn readonly() -> Response {
    api::fail(
        StatusCode::METHOD_NOT_ALLOWED,
        "read_only",
        "this server is read only",
    )
}

/// What the Go side answers when it cannot say what went wrong: the detail goes
/// to the log, because it may name a path on this machine.
fn internal() -> Response {
    api::fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "internal error",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_named_by_what_it_holds() {
        // Twelve hex characters of the digest, which is what the address in the
        // studio's menu carries.
        let name = version(b"a picture");
        assert_eq!(name.len(), 12);
        assert!(name.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(name, version(b"another picture"));
    }

    #[test]
    fn the_four_pictures_a_browser_shows_without_running_anything() {
        assert_eq!(
            picture_type(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
            Some("image/png")
        );
        assert_eq!(
            picture_type(b"\xff\xd8\xff\xe0\x00\x10JFIF"),
            Some("image/jpeg")
        );
        assert_eq!(picture_type(b"GIF89a\x01\x00"), Some("image/gif"));
        assert_eq!(picture_type(b"GIF87a\x01\x00"), Some("image/gif"));
        assert_eq!(
            picture_type(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Some("image/webp")
        );

        // And the ones it does not: SVG can carry script, and a truncated
        // container is not a picture either.
        assert_eq!(
            picture_type(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            None
        );
        assert_eq!(picture_type(b"RIFF\x24\x00\x00\x00WAVEfmt "), None);
        assert_eq!(picture_type(b"RIFF\x24\x00\x00\x00WEB"), None);
        assert_eq!(picture_type(b""), None);
    }

    #[test]
    fn an_address_is_the_bare_one_that_was_typed() {
        // The corpus is the one Go's `mail.ParseAddress` was asked, and these are
        // the answers it gave: what it refuses and what it reads as a name or a
        // rewritten address are both not the address that was typed.
        for good in [
            "ada@example.com",
            "a@b",
            "ada@example",
            "ada@-example.com",
            "ada@ex_ample.com",
            "ada@[127.0.0.1]",
            "ada@[IPv6:::1]",
            "挪威@example.com",
        ] {
            assert!(well_formed_email(good), "{good:?} is an address");
        }
        for bad in [
            "",
            "ada",
            "ada@",
            "@example.com",
            "Ada <ada@example.com>",
            "ada@example.com.",
            ".ada@example.com",
            "ada..lovelace@example.com",
            "ada@example..com",
            "ada lovelace@example.com",
            "ada@exa mple.com",
            "a@b@c",
            // Quoted local parts parse but come back unquoted, so they are not
            // the address as typed either.
            "\"ada\"@example.com",
            // A domain literal has to be an address, and IPv6 has to say so.
            "ada@[999.1.1.1]",
            "ada@[::1]",
            "ada@example.com,",
            "ada@example.com (comment)",
            "ada\t@example.com",
        ] {
            assert!(!well_formed_email(bad), "{bad:?} is not an address");
        }
        // The longest address SMTP carries, and one character past it.
        let longest = format!("a@{}com", "b".repeat(250));
        assert_eq!(longest.len(), 255);
        assert!(!well_formed_email(&longest));
        let within = format!("a@{}com", "b".repeat(249));
        assert_eq!(within.len(), 254);
        assert!(well_formed_email(&within));
    }

    #[test]
    fn a_profile_is_stored_the_way_the_go_side_stores_one() {
        let dir = tempfile::tempdir().unwrap();
        let profile = wire::Profile {
            name: "  Ada  ".to_owned(),
            email: " ada@example.com ".to_owned(),
        };
        save_profile(dir.path(), &profile).unwrap();

        // Trimmed, in the Go field order, with the moment last: the same bytes
        // both implementations write, so either can read the other's.
        let written = std::fs::read_to_string(dir.path().join(PROFILE_FILE)).unwrap();
        let stored: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(stored["version"], 1);
        assert_eq!(stored["name"], "Ada");
        assert_eq!(stored["email"], "ada@example.com");
        assert!(written.contains("\n  \"updated_at\": \""));
        assert!(written.ends_with("\n"));

        // An empty name and address are left out of the file, the way Go leaves
        // them out, and read back as the empty profile.
        save_profile(
            dir.path(),
            &wire::Profile {
                name: String::new(),
                email: String::new(),
            },
        )
        .unwrap();
        let written = std::fs::read_to_string(dir.path().join(PROFILE_FILE)).unwrap();
        assert!(!written.contains("\"name\""));
        assert!(!written.contains("\"email\""));
        assert_eq!(load_profile(dir.path()).unwrap().name, "");

        // A value a form can correct is named with the field it came from.
        let long = wire::Profile {
            name: "a".repeat(MAX_NAME_LENGTH + 1),
            email: String::new(),
        };
        assert!(matches!(
            save_profile(dir.path(), &long),
            Err(Refusal::Field("name", _))
        ));
        let control = wire::Profile {
            name: "Ada\u{7}".to_owned(),
            email: String::new(),
        };
        assert!(matches!(
            save_profile(dir.path(), &control),
            Err(Refusal::Field("name", _))
        ));
        let not_an_address = wire::Profile {
            name: "Ada".to_owned(),
            email: "ada".to_owned(),
        };
        assert!(matches!(
            save_profile(dir.path(), &not_an_address),
            Err(Refusal::Field("email", _))
        ));
    }

    #[test]
    fn a_picture_is_stored_by_the_bytes_it_is_and_not_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            save_avatar(dir.path(), b"GIF89a\x01\x00").unwrap(),
            "image/gif"
        );
        assert_eq!(
            load_avatar(dir.path()).unwrap().map(|(_, kind)| kind),
            Some("image/gif")
        );

        // Something that is not one of the four is refused with what a person
        // can act on, and nothing is written.
        let refused = save_avatar(dir.path(), b"<svg/>").unwrap_err();
        assert_eq!(refused, "a picture has to be PNG, JPEG, GIF or WebP");

        // Taking one away twice is the state that was asked for.
        take_avatar(dir.path()).unwrap();
        take_avatar(dir.path()).unwrap();
        assert!(load_avatar(dir.path()).unwrap().is_none());
    }

    #[test]
    fn a_range_is_read_the_way_the_go_side_reads_one() {
        // The whole picture when nothing was asked, and one part when one was.
        assert!(
            wanted("bytes=0-", 10)
                .unwrap()
                .is_some_and(|one| { (one.start, one.length) == (0, 10) })
        );
        assert!(
            wanted("bytes=2-4", 10)
                .unwrap()
                .is_some_and(|one| { (one.start, one.length) == (2, 3) })
        );
        // A range that runs past the end stops at it, and a suffix is counted
        // back from it.
        assert!(
            wanted("bytes=8-99", 10)
                .unwrap()
                .is_some_and(|one| { (one.start, one.length) == (8, 2) })
        );
        assert!(
            wanted("bytes=-3", 10)
                .unwrap()
                .is_some_and(|one| { (one.start, one.length) == (7, 3) })
        );
        assert!(
            wanted("bytes=-99", 10)
                .unwrap()
                .is_some_and(|one| { (one.start, one.length) == (0, 10) })
        );

        // Two ranges are not spliced here: the whole picture is the answer.
        assert!(wanted("bytes=0-1,4-5", 10).unwrap().is_none());

        // And the two ways a range cannot be answered at all, which are told
        // apart because Go tells them apart.
        assert!(matches!(
            wanted("bytes=10-", 10),
            Err(RangeError::NotOverlapping)
        ));
        assert!(matches!(
            wanted("items=0-1", 10),
            Err(RangeError::Malformed)
        ));
        assert!(matches!(
            wanted("bytes=5-1", 10),
            Err(RangeError::Malformed)
        ));
        assert!(matches!(wanted("bytes=x-", 10), Err(RangeError::Malformed)));
        assert!(matches!(wanted("bytes=", 10), Ok(None)));
    }

    #[test]
    fn a_name_a_caller_already_holds_is_a_picture_it_already_has() {
        let etag = "\"abc123\"";
        assert!(etag_matches(etag, etag, false));
        assert!(etag_matches(&format!("W/{etag}"), etag, true));
        // A weak name is not the same bytes, which is what a range needs.
        assert!(!etag_matches(&format!("W/{etag}"), etag, false));
        assert!(etag_matches("*", etag, false));
        assert!(etag_matches(&format!("\"other\", {etag}"), etag, false));
        assert!(!etag_matches("\"other\"", etag, false));
        // A list that stops being a list of names stops being read.
        assert!(!etag_matches(&format!("garbage, {etag}"), etag, false));
    }

    #[test]
    fn a_profile_and_a_picture_are_read_the_way_the_go_side_writes_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".kite/secrets")).unwrap();

        // A project that never stored either has an empty profile and no
        // picture, which is not an error.
        let empty = load_profile(dir.path()).unwrap();
        assert_eq!((empty.name.as_str(), empty.email.as_str()), ("", ""));
        assert!(load_avatar(dir.path()).unwrap().is_none());

        std::fs::write(
            dir.path().join(PROFILE_FILE),
            br#"{
  "version": 1,
  "name": "Ada",
  "email": "ada@example.com",
  "updated_at": "2026-01-02T03:04:05Z"
}"#,
        )
        .unwrap();
        let profile = load_profile(dir.path()).unwrap();
        assert_eq!(profile.name, "Ada");
        assert_eq!(profile.email, "ada@example.com");

        std::fs::write(dir.path().join(AVATAR_FILE), b"GIF89a\x01\x00").unwrap();
        let (data, kind) = load_avatar(dir.path()).unwrap().expect("a picture");
        assert_eq!(data, b"GIF89a\x01\x00");
        assert_eq!(kind, "image/gif");

        // A file that is not one of the four is refused rather than served, and
        // so is a profile written by a later version: both are read, not
        // rendered.
        std::fs::write(dir.path().join(AVATAR_FILE), b"<svg/>").unwrap();
        assert!(load_avatar(dir.path()).is_err());
        std::fs::write(dir.path().join(PROFILE_FILE), br#"{"version":2}"#).unwrap();
        assert!(load_profile(dir.path()).is_err());
    }
}
