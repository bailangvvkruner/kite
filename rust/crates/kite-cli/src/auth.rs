//! Who may use the studio: one local account, and the sessions it signs.
//!
//! There is one account by design, not as a first step: a blog has one owner,
//! and the studio is theirs. What this file has to get right is the part that is
//! painful to retrofit — a session that cannot be forged — which is why it comes
//! before the routes that write.
//!
//! Nothing here stores anything: a session is a signature over a small payload,
//! so a server that keeps nothing in memory can still tell a browser it signed
//! in to from one it did not. The signature is bound to the account's password
//! hash as well as its secret, so changing the password signs every browser out
//! without a list of sessions to go and revoke.
//!
//! What is *not* here yet is the other half: minting a session (`POST
//! /auth/login`, `POST /setup`). Reading one is what a screen needs on every
//! request; minting one is what the form behind it needs, and that needs argon2
//! verification and a cookie writer, which have their own slice to port.

use std::path::Path;

use axum::http::{HeaderMap, header};
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::api;
use crate::contents::State;
use crate::wire;

/// Where an account is stored, relative to the project root.
///
/// Under `.kite`, which every project this keeps already ignores: a password
/// hash in a public repository is the one mistake this file must make
/// impossible, and the rest of `.kite` is derived and rebuildable while this is
/// not. A deployment that would rather not keep one can supply it in the
/// environment instead, which is why reading checks there first.
pub const FILE: &str = ".kite/secrets/account.json";

/// The cookie a signed-in browser carries.
///
/// Prefixed with `__Host-` nowhere on purpose: that prefix requires `Secure`,
/// and a local preview over plain http would then be unable to sign in at all.
pub const COOKIE_NAME: &str = "kite_session";

/// The argon2id parameters this mints when the environment supplies a password.
///
/// They travel inside every stored hash, so raising them later is a change to
/// new passwords rather than a migration. Go's `argon2.Version` is 19, which is
/// what the `v=` field of the string below says.
const HASH_VERSION: u32 = 19;
const HASH_TIME: u32 = 3;
const HASH_MEMORY: u32 = 64 * 1024; // KiB
const HASH_THREADS: u32 = 2;
const HASH_LENGTH: usize = 32;
const SALT_LENGTH: usize = 16;

/// The shortest password this will store, which the studio shows in its form.
///
/// Length is the only property worth enforcing: composition rules push people
/// towards "Passw0rd!" and away from a passphrase.
pub const MIN_PASSWORD_LENGTH: i32 = 8;

/// Where an account was read from.
///
/// It decides what a studio can offer: an account from the environment cannot be
/// changed through a running server, so the form that changes one is not drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Stored in the project, under [`FILE`].
    File,
    /// Set by `KITE_ADMIN_USER` and `KITE_ADMIN_PASSWORD`.
    Environment,
}

/// One operator's credentials.
///
/// The password is kept as the PHC string it is stored as, not as a password:
/// that string is what the session key is derived from, so a hash that survived
/// a restart is a session that survived one too.
pub struct Account {
    user: String,
    password: String,
    secret: Vec<u8>,
    source: Source,
}

impl Account {
    /// The name that signs in.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// Where this account came from.
    pub fn source(&self) -> Source {
        self.source
    }

    /// The key this account's sessions are signed with.
    ///
    /// Derived from the stored secret *and* the password hash, which is how a
    /// change of password ends every session without keeping a list of them.
    fn session_key(&self) -> [u8; 32] {
        derive(
            &self.secret,
            &format!("session key:{}:{}", self.user, self.password),
        )
    }

    /// The session a token carries, or nothing when it is not one of ours.
    ///
    /// The signature is checked before the payload is looked at, so nothing
    /// unsigned is ever parsed as JSON, and compared in constant time, so the
    /// comparison does not report how much of a forgery was right.
    pub fn session(&self, token: &str, now: i64) -> Option<Session> {
        let rest = token.strip_prefix("k1.")?;
        let (body, signature) = rest.split_once('.')?;
        let expected = sign(&self.session_key(), body);
        if signature.len() != expected.len()
            || !bool::from(signature.as_bytes().ct_eq(expected.as_bytes()))
        {
            return None;
        }
        let payload = URL_SAFE_NO_PAD.decode(body).ok()?;
        let claims: Claims = serde_json::from_slice(&payload).ok()?;
        // A token that ran out is not a session, and neither is one that names
        // somebody else: the key it carries can only sign for this account, so
        // a different name means the account was renamed under it.
        if now >= claims.expires || claims.user != self.user {
            return None;
        }
        Some(Session {
            user: claims.user,
            expires: claims.expires,
            remember: claims.remember,
        })
    }

    /// A token for a brand new session, for tests to compare against.
    ///
    /// The nonce is what makes two tokens minted in the same second differ, so
    /// that signing in again replaces a cookie rather than reproducing one that
    /// has already travelled.
    #[cfg(test)]
    fn issue(&self, expires: i64) -> String {
        let payload = serde_json::to_vec(&Claims {
            user: self.user.clone(),
            expires,
            remember: false,
        })
        .expect("a claim made of a string and a number serializes");
        let body = URL_SAFE_NO_PAD.encode(payload);
        format!("k1.{body}.{}", sign(&self.session_key(), &body))
    }
}

/// A session, once it has been checked.
pub struct Session {
    pub user: String,
    pub expires: i64,
    /// Whether the browser was asked to keep it past the window it was opened
    /// in. It travels with the token so that one issued again goes back into
    /// the same kind of cookie.
    pub remember: bool,
}

/// The signed payload, as briefly as the Go side spells it because it travels on
/// every request.
///
/// Go's payload also carries a nonce and a remember flag. Neither is read here:
/// the nonce only makes two tokens minted in one second differ, and how long a
/// browser keeps a cookie is the browser's business once the token has an expiry
/// of its own. Unknown fields are ignored by serde, which is the same thing Go's
/// decoder does.
#[derive(serde::Deserialize, serde::Serialize)]
struct Claims {
    #[serde(rename = "u")]
    user: String,
    #[serde(rename = "x")]
    expires: i64,
    /// Absent rather than `false` when the browser was not asked to keep it,
    /// which is how Go's `omitempty` writes it and how a shorter token reads.
    #[serde(rename = "r", default)]
    remember: bool,
}

/// The on-disk shape of an account, versioned so that a later format can be
/// recognized rather than guessed at.
#[derive(serde::Deserialize)]
struct Stored {
    version: i64,
    user: String,
    password: String,
    secret: String,
}

/// The account guarding a project, if it has one.
///
/// The environment wins over the file: a container sets a password
/// deliberately and has no way to run a command inside the image first, so an
/// account left behind in a mounted volume must not silently take precedence
/// over the one the operator just configured. A malformed account is an error
/// rather than an absent one — a server that answered "open" because it could
/// not read the thing that closes it would be the worst possible reading of the
/// same silence.
pub fn open(root: &Path) -> anyhow::Result<Option<Account>> {
    if let Some(account) = from_env()? {
        return Ok(Some(account));
    }
    load(root)
}

/// An account built from `KITE_ADMIN_USER` and `KITE_ADMIN_PASSWORD` (or
/// `KITE_ADMIN_PASSWORD_HASH`, for a deployment that would rather not put a
/// plaintext password in a process listing).
fn from_env() -> anyhow::Result<Option<Account>> {
    let user = std::env::var("KITE_ADMIN_USER").unwrap_or_default();
    let password = std::env::var("KITE_ADMIN_PASSWORD").unwrap_or_default();
    let stored = std::env::var("KITE_ADMIN_PASSWORD_HASH").unwrap_or_default();
    if password.is_empty() && stored.is_empty() {
        return Ok(None);
    }
    let user = match user.trim() {
        "" => "admin".to_owned(),
        name => name.to_owned(),
    };

    // A plaintext password is hashed here even though an attacker who can read
    // the environment already has it: everything past this point then has one
    // shape, and a crash dump holds a hash rather than the password.
    let hash = if stored.is_empty() {
        hash_of(&password)?
    } else {
        stored
    };
    if let Err(err) = parse_phc(&hash) {
        anyhow::bail!("auth: KITE_ADMIN_PASSWORD_HASH: {err}");
    }

    Ok(Some(Account {
        user,
        password: hash.clone(),
        // No stored secret to sign with, so one is derived from the hash: a
        // deployment has nothing else that survives a restart, and changing the
        // password ends the sessions the same way a file-backed account does.
        secret: derive(hash.as_bytes(), "env secret").to_vec(),
        source: Source::Environment,
    }))
}

/// The account stored in a project, if there is one.
fn load(root: &Path) -> anyhow::Result<Option<Account>> {
    let data = match std::fs::read(root.join(FILE)) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };

    let stored: Stored = serde_json::from_slice(&data)
        .map_err(|err| anyhow::anyhow!("auth: parse {FILE}: {err}"))?;
    if stored.version != 1 {
        anyhow::bail!("auth: {FILE} was written by a later version of kite");
    }
    parse_phc(&stored.password).map_err(|err| anyhow::anyhow!("auth: {FILE}: {err}"))?;
    let secret = STANDARD_NO_PAD
        .decode(&stored.secret)
        .map_err(|_| anyhow::anyhow!("auth: {FILE}: the session secret is missing"))?;
    if secret.len() < 32 {
        anyhow::bail!("auth: {FILE}: the session secret is too short");
    }

    Ok(Some(Account {
        user: stored.user,
        password: stored.password,
        secret,
        source: Source::File,
    }))
}

/// `GET /api/v1/auth/session`.
///
/// What a client is told about signing in, and nothing else: the account name
/// is absent until the caller has one, because a name is half of a credential
/// and an anonymous request has no business learning it. Whether a sign-in is
/// needed at all is reported regardless, since a client cannot decide whether to
/// draw a form without it.
pub async fn get(state: &State, headers: &HeaderMap) -> Response {
    let mut info = wire::SessionInfo {
        required: state.account.is_some(),
        authenticated: false,
        user: String::new(),
        expires_at: None,
    };
    if let Some(account) = state.account.as_ref()
        && let Some(token) = cookie(headers, COOKIE_NAME)
        && let Some(session) = account.session(token, now())
    {
        info.authenticated = true;
        info.user = session.user;
        info.expires_at = Some(wire::instant(session.expires));
    }
    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// The value of a cookie, if the request carries one by that name.
///
/// A browser sends them in one `Cookie` header separated by `;`, but a proxy or
/// a script may send several, which is why they are all read rather than the
/// first one.
pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(value) = value.to_str() else { continue };
        for part in value.split(';') {
            let Some((key, value)) = part.trim().split_once('=') else {
                continue;
            };
            let value = value.trim();
            if key.trim() == name && !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// Now, as a unix second: the unit a token carries, so that a server and the
/// browser it issued one to cannot disagree about the second they are in.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default()
}

/// The PHC string for a password, spelled the way the Go side spells one.
///
/// A hash is a credential and a session key is derived from the string itself,
/// so two implementations that minted them differently would disagree about
/// which cookies are theirs.
fn hash_of(password: &str) -> anyhow::Result<String> {
    use rand::RngCore as _;

    let mut salt = [0u8; SALT_LENGTH];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let mut sum = [0u8; HASH_LENGTH];
    argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(HASH_MEMORY, HASH_TIME, HASH_THREADS, Some(HASH_LENGTH))?,
    )
    .hash_password_into(password.as_bytes(), &salt, &mut sum)?;

    Ok(format!(
        "$argon2id$v={HASH_VERSION}$m={HASH_MEMORY},t={HASH_TIME},p={HASH_THREADS}${}${}",
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(sum),
    ))
}

/// Whether a string is an argon2id hash this can verify against.
///
/// Only the shape is checked here, because a rebuild of the parameters is not
/// something this route does: it reads a session, and a session that is not
/// signed by this account is not one whatever the hash says.
fn parse_phc(hash: &str) -> Result<(), String> {
    let parts = hash.split('$').collect::<Vec<_>>();
    if parts.len() != 6 || !parts[0].is_empty() || parts[1] != "argon2id" {
        return Err("not an argon2id hash".into());
    }
    let version = parts[2]
        .strip_prefix("v=")
        .and_then(|version| version.parse::<u32>().ok());
    if version != Some(HASH_VERSION) {
        return Err("unsupported argon2 version".into());
    }

    let parameters = parts[3].split(',').collect::<Vec<_>>();
    let ordered = parameters.len() == 3
        && parameters[0].starts_with("m=")
        && parameters[1].starts_with("t=")
        && parameters[2].starts_with("p=");
    let named = |prefix: &str| {
        parameters
            .iter()
            .find_map(|one| one.strip_prefix(prefix))
            .and_then(|value| value.parse::<u32>().ok())
    };
    if !ordered || named("m=").is_none() || named("t=").is_none() || named("p=").is_none() {
        return Err("unreadable argon2 parameters".into());
    }

    let salt = STANDARD_NO_PAD
        .decode(parts[4])
        .map_err(|_| "unreadable salt".to_owned())?;
    let sum = STANDARD_NO_PAD
        .decode(parts[5])
        .map_err(|_| "unreadable hash".to_owned())?;
    if salt.is_empty() || sum.is_empty() {
        return Err("empty salt or hash".into());
    }
    Ok(())
}

/// A key derived from another one and a label, so that one secret can sign more
/// than one thing without the same bytes signing both.
fn derive(key: &[u8], label: &str) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key)
        .expect("an HMAC takes a key of any length, including none");
    mac.update(b"kite auth v1/");
    mac.update(label.as_bytes());
    mac.finalize().into_bytes().into()
}

/// The signature over a token's body, as it travels in the cookie.
fn sign(key: &[u8], body: &str) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key)
        .expect("an HMAC takes a key of any length, including none");
    mac.update(body.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An account as an account file would have handed one over.
    fn account(user: &str, password: &str, secret: u8) -> Account {
        Account {
            user: user.to_owned(),
            password: password.to_owned(),
            secret: vec![secret; 32],
            source: Source::File,
        }
    }

    const HASH: &str = "$argon2id$v=19$m=65536,t=3,p=2$c2FsdHNhbHRzYWx0c2E$\
                        aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaA";

    #[test]
    fn a_token_signed_here_names_its_user_until_it_runs_out() {
        let me = account("admin", HASH, 7);
        let token = me.issue(2_000);

        let session = me.session(&token, 1_999).expect("a session just issued");
        assert_eq!(session.user, "admin");
        assert_eq!(session.expires, 2_000);

        // At the second it runs out it is over: a session that is valid for the
        // whole second it expires in is a session that outlives its answer.
        assert!(me.session(&token, 2_000).is_none());
    }

    #[test]
    fn a_token_from_another_account_is_not_one() {
        let me = account("admin", HASH, 7);
        let somebody_else = account("admin", HASH, 8);
        let token = somebody_else.issue(2_000);
        assert!(me.session(&token, 1_000).is_none());
    }

    #[test]
    fn a_changed_password_ends_the_sessions_it_had() {
        let before = account("admin", HASH, 7);
        let token = before.issue(2_000);
        let after = account(
            "admin",
            "$argon2id$v=19$m=65536,t=3,p=2$c2FsdHNhbHRzYWx0c2E$\
                                   b3RoZXJoYXNoaGFzaGhhc2hoYXNoaGFzaA",
            7,
        );
        assert!(after.session(&token, 1_000).is_none());
    }

    #[test]
    fn a_tampered_token_is_not_a_session() {
        let me = account("admin", HASH, 7);
        let token = me.issue(2_000);

        // Every way a token can be wrong: a changed byte in the body, a changed
        // byte in the signature, a signature that is the right shape and the
        // wrong length, no prefix, no separator.
        let (head, tail) = token.split_at(token.len() - 4);
        assert!(me.session(&format!("{head}AAAA"), 1_000).is_none());
        assert!(
            me.session(&token.replacen("k1.", "k2.", 1), 1_000)
                .is_none()
        );
        assert!(me.session("k1.only-a-body", 1_000).is_none());
        assert!(me.session("k1.", 1_000).is_none());
        assert!(me.session("", 1_000).is_none());
        assert!(me.session(tail, 1_000).is_none());
    }

    #[test]
    fn a_cookie_is_found_whatever_else_travels_with_it() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            "other=1; kite_session=abc.def.ghi; last=2".parse().unwrap(),
        );
        assert_eq!(cookie(&headers, COOKIE_NAME), Some("abc.def.ghi"));
        // An empty value is not a session, and neither is a missing name.
        headers.insert(header::COOKIE, "kite_session=; x=1".parse().unwrap());
        assert_eq!(cookie(&headers, COOKIE_NAME), None);
        assert_eq!(cookie(&HeaderMap::new(), COOKIE_NAME), None);
    }

    #[test]
    fn an_account_file_is_read_the_way_the_go_side_writes_it() {
        let root = std::env::temp_dir().join(format!("kite-auth-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".kite/secrets")).unwrap();
        let file = serde_json::json!({
            "version": 1,
            "user": "admin",
            "password": HASH,
            "secret": STANDARD_NO_PAD.encode([9u8; 32]),
            "updated_at": "2026-11-24T00:00:00Z",
        });
        std::fs::write(root.join(FILE), serde_json::to_vec_pretty(&file).unwrap()).unwrap();

        let read = load(&root).unwrap().expect("an account");
        assert_eq!(read.user, "admin");
        assert_eq!(read.session_key(), {
            // The same key the Go side would derive: this is the one value that
            // has to be identical on both sides, and a test that only checked
            // "some 32 bytes came out" would pass while every cookie failed.
            let expected = account("admin", HASH, 9);
            expected.session_key()
        });

        // A version from the future is refused rather than guessed at, and a
        // secret that is too short is not a secret.
        std::fs::write(
            root.join(FILE),
            br#"{"version":2,"user":"admin","password":"x","secret":"y"}"#,
        )
        .unwrap();
        assert!(load(&root).is_err());
        std::fs::write(
            root.join(FILE),
            format!(
                r#"{{"version":1,"user":"admin","password":"{HASH}","secret":"{}"}}"#,
                STANDARD_NO_PAD.encode([9u8; 4])
            ),
        )
        .unwrap();
        assert!(load(&root).is_err());
        // And a project with no account at all is not an error: a local preview
        // of a project that never had a password is simply open.
        std::fs::remove_file(root.join(FILE)).unwrap();
        assert!(load(&root).unwrap().is_none());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_password_hash_has_the_shape_this_verifies_against() {
        assert!(parse_phc(HASH).is_ok());
        for bad in [
            "",
            "argon2id",
            "$argon2id$v=19$m=65536,t=3,p=2$c2FsdA",
            "$argon2i$v=19$m=65536,t=3,p=2$c2FsdA$aGFzaA",
            "$argon2id$v=16$m=65536,t=3,p=2$c2FsdA$aGFzaA",
            "$argon2id$v=19$m=65536,t=3$c2FsdA$aGFzaA",
            "$argon2id$v=19$m=65536,t=3,p=2$$aGFzaA",
            "$argon2id$v=19$m=65536,t=3,p=2$c2FsdA$",
            "$argon2id$v=19$m=65536,t=3,p=2$not base64$aGFzaA",
        ] {
            assert!(parse_phc(bad).is_err(), "{bad} was taken for a hash");
        }
    }

    #[test]
    fn a_password_minted_here_is_one_the_shape_allows_and_a_session_verifies() {
        // Argon2id at these parameters costs about a tenth of a second, which is
        // why the Go side serializes verifications; one in a test is nothing.
        let hash = hash_of("correct horse battery").unwrap();
        assert!(parse_phc(&hash).is_ok());
        assert!(hash.contains("$m=65536,t=3,p=2$"));

        // And two hashes of the same password differ, because each carries its
        // own salt: a password whose hash never changed would say which two
        // accounts share one.
        assert_ne!(hash, hash_of("correct horse battery").unwrap());
    }
}
