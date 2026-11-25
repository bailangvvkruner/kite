//! What the studio knows about the person using it.
//!
//! This is the read half of `/account`: who is signed in, whether they may
//! change that, and how they are shown. It is the menu the studio draws in its
//! corner, and the editor asks for it as soon as the app has a session -- so it
//! is what stands between a Rust server and an editor that renders.
//!
//! Everything here is stored beside the account, under `.kite/secrets`, and for
//! the same reason: a name and a picture are the author's, not the site's, and a
//! build on another machine must not be able to read them.

use std::path::Path;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest as _, Sha256};

use crate::api;
use crate::auth::{Account, Source};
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
    let info = describe(state, headers);
    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// The answer, for the caller whose cookie is in `headers`.
fn describe(state: &State, headers: &HeaderMap) -> wire::AccountInfo {
    let writable = state.writable;
    let account = state.account.as_ref();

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

    info.session = session_of(state, headers, account);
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
fn session_of(
    _state: &State,
    headers: &HeaderMap,
    account: Option<&Account>,
) -> Option<wire::AccountSession> {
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
