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
use axum::response::{IntoResponse, Response};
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
fn describe(state: &State, headers: &HeaderMap, issued: Option<&auth::Session>) -> wire::AccountInfo {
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

    #[derive(serde::Deserialize)]
    struct Stored {
        version: i64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        email: String,
    }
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
pub async fn avatar(state: &State) -> Response {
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
            eprintln!("read avatar: {err}");
            return api::fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                &err.to_string(),
            );
        }
    };

    use axum::http::header;
    let etag = format!("\"{}\"", version(&data));
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, kind),
            (
                header::HeaderName::from_static("x-content-type-options"),
                "nosniff",
            ),
            (
                header::HeaderName::from_static("content-security-policy"),
                "default-src 'none'",
            ),
            (header::ETAG, etag.as_str()),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        data,
    )
        .into_response()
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
        let user = if user.is_empty() { "admin".to_owned() } else { user };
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
        Ok(response) => {
            with_cookie(response, &auth::cleared_cookie(auth::secure(headers)))
        }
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
fn refused_account(refused: Refused) -> Response {
    match refused {
        Refused::Field { field, message } => api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            field,
            &message,
        ),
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
        Refused::Changed => api::fail(
            StatusCode::CONFLICT,
            "conflict",
            Refused::Changed.message(),
        ),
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
