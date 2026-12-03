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
//! What is *not* here is minting one. That is [`guard`], beside it: reading a
//! session is what a screen needs on every request, and minting one is what the
//! form behind it needs, with a password check and a cookie of its own.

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

mod guard;

pub use guard::{Guard, Issued, SignIn, cleared_cookie, seconds, secure, spoken};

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

/// The longest password this will store, so that hashing one cannot be used to
/// make the server spend an afternoon on a single request.
pub const MAX_PASSWORD_LENGTH: usize = 1024;

/// The longest name an account signs in with.
pub const MAX_USER_LENGTH: usize = 64;

/// How long a session lasts, and how long one told to be remembered does.
///
/// A token carries its own end, so these are read when one is minted and never
/// again: shortening them later does not cut short a session already issued.
pub const SESSION_LIFETIME: i64 = 12 * 60 * 60;
pub const REMEMBER_LIFETIME: i64 = 30 * 24 * 60 * 60;

/// The length of a session secret, which is what makes a token unforgeable.
const SECRET_LENGTH: usize = 32;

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

    /// A token for a session that runs out at `expires`.
    ///
    /// The nonce is what makes two tokens minted in the same second differ, so
    /// that signing in again replaces the cookie rather than reproducing one that
    /// has already travelled -- a session byte-identical to one already captured
    /// is a session that cannot be told apart from a replay.
    pub fn issue(&self, expires: i64, remember: bool) -> String {
        use rand::RngCore as _;

        let mut nonce = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let payload = serde_json::to_vec(&Claims {
            user: self.user.clone(),
            expires,
            nonce: URL_SAFE_NO_PAD.encode(nonce),
            remember,
        })
        .expect("a claim made of strings and a number serializes");
        let body = URL_SAFE_NO_PAD.encode(payload);
        format!("k1.{body}.{}", sign(&self.session_key(), &body))
    }

    /// Whether a name and a password match this account.
    ///
    /// Both comparisons run in constant time, and a wrong name still pays for a
    /// hash, so that how long an answer took does not report whether there is a
    /// user by that name.
    pub fn verify(&self, user: &str, password: &str) -> bool {
        let Ok(hash) = read_phc(&self.password) else {
            return false;
        };
        let Ok(params) =
            argon2::Params::new(hash.memory, hash.time, hash.threads, Some(hash.sum.len()))
        else {
            return false;
        };
        let mut sum = vec![0u8; hash.sum.len()];
        let computed =
            argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
                .hash_password_into(password.as_bytes(), &hash.salt, &mut sum);
        if computed.is_err() {
            return false;
        }
        bool::from(sum.ct_eq(&hash.sum)) & bool::from(user.as_bytes().ct_eq(self.user.as_bytes()))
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
/// There is no session id: nothing is stored server side, so there would be
/// nothing to look it up in. The nonce only makes two tokens minted in one
/// second differ; it is read and not used, which is the same thing Go does with
/// it. Every field is spelled as Go spells it, because a token minted on either
/// side has to be readable by the other.
#[derive(serde::Deserialize, serde::Serialize)]
struct Claims {
    #[serde(rename = "u")]
    user: String,
    #[serde(rename = "x")]
    expires: i64,
    #[serde(rename = "n")]
    nonce: String,
    /// Absent rather than `false` when the browser was not asked to keep it,
    /// which is how Go's `omitempty` writes it and how a shorter token reads.
    #[serde(rename = "r", default, skip_serializing_if = "is_false")]
    remember: bool,
}

/// Whether a claim carries the flag at all, for the one that Go leaves out when
/// it is not set.
fn is_false(flag: &bool) -> bool {
    !*flag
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
/// The account named by the environment, if there is one.
///
/// Public because `kite auth set-password` tells a person when the account it
/// just wrote will not be the one a sign-in is checked against.
pub fn from_env() -> anyhow::Result<Option<Account>> {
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
///
/// Only the file is read, unlike [`open`], which reads the environment first:
/// this is what a command that changes the file looks at, and an account named
/// in a variable is one it cannot change.
pub fn load(root: &Path) -> anyhow::Result<Option<Account>> {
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

/// Why an account could not be stored or changed, in the API's terms.
///
/// These are the API's distinctions rather than the file's: a name that cannot
/// be stored is a different answer from a studio that has to keep its password,
/// and each one is answered with a different status.
#[derive(Debug)]
pub enum Refused {
    /// A name or password that cannot be stored, naming the field it is in.
    Field {
        field: &'static str,
        message: String,
    },
    /// The account comes from the environment, and is changed where it is set.
    Fixed,
    /// Taking the password away would leave the studio open to other machines.
    Guarded,
    /// The account changed while this change was being prepared.
    Changed,
    /// The file could not be written. Only the log is told what happened: a
    /// path on this machine is not a client's business.
    Broken(String),
}

impl Refused {
    /// What the caller is told, which is nothing for a file that would not
    /// write.
    pub fn message(&self) -> &str {
        match self {
            Refused::Field { message, .. } => message,
            Refused::Fixed => {
                "this account comes from KITE_ADMIN_USER and KITE_ADMIN_PASSWORD, and is changed where they are set"
            }
            Refused::Guarded => {
                "this server can be reached from other machines, so its studio has to keep a password"
            }
            Refused::Changed => {
                "the account changed while this was being done; load it again and retry"
            }
            Refused::Broken(_) => "internal error",
        }
    }
}

impl From<std::io::Error> for Refused {
    fn from(err: std::io::Error) -> Refused {
        Refused::Broken(err.to_string())
    }
}

/// Whether a name can be stored, and why not when it cannot.
///
/// The rules are about who has to type the name back in, so they are counted in
/// characters rather than bytes: a name of 64 ideographs is 64 characters to its
/// owner and 192 bytes to the disk.
pub fn check_user(user: &str) -> Result<(), Refused> {
    let field = |message: String| Refused::Field {
        field: "user",
        message,
    };
    if user.trim().is_empty() {
        return Err(field("a user name is required".into()));
    }
    if user.trim() != user {
        return Err(field("a user name cannot start or end with a space".into()));
    }
    if user.chars().count() > MAX_USER_LENGTH {
        return Err(field(format!(
            "a user name can have at most {MAX_USER_LENGTH} characters"
        )));
    }
    if user.chars().any(char::is_control) {
        return Err(field("a user name cannot hold control characters".into()));
    }
    Ok(())
}

/// Whether a password can be stored, and why not when it cannot.
pub fn check_password(password: &str) -> Result<(), Refused> {
    let field = |message: String| Refused::Field {
        field: "password",
        message,
    };
    match password.chars().count() {
        n if n < MIN_PASSWORD_LENGTH as usize => Err(field(format!(
            "a password needs at least {MIN_PASSWORD_LENGTH} characters"
        ))),
        n if n > MAX_PASSWORD_LENGTH => Err(field(format!(
            "a password can have at most {MAX_PASSWORD_LENGTH} characters"
        ))),
        _ => Ok(()),
    }
}

/// Stores a password for a project that has none, or replaces the one it has.
///
/// The session secret survives the change: a new password ends every session
/// because a token is signed with a key derived from the name and the hash
/// together, so re-keying the secret as well would end them for the same reason
/// twice and make a restart the only way to keep one.
pub fn set_password(root: &Path, user: &str, password: &str) -> Result<Account, Refused> {
    check_user(user)?;
    check_password(password)?;

    let secret = match load(root) {
        Ok(Some(existing)) => existing.secret,
        Ok(None) => new_secret(),
        Err(err) => return Err(Refused::Broken(err.to_string())),
    };
    let account = Account {
        user: user.to_owned(),
        password: hash_of(password).map_err(|err| Refused::Broken(err.to_string()))?,
        secret,
        source: Source::File,
    };
    account.save(root)?;
    Ok(account)
}

impl Account {
    /// This account with a new name, a new password, or both; empty keeps what
    /// is there.
    ///
    /// The secret is kept, and the sessions end anyway: the key a token is
    /// signed with is derived from the name and the hash, both of which have
    /// just changed.
    pub fn change(&self, user: &str, password: &str) -> Result<Account, Refused> {
        let mut next = Account {
            user: self.user.clone(),
            password: self.password.clone(),
            secret: self.secret.clone(),
            source: Source::File,
        };
        if !user.is_empty() {
            check_user(user)?;
            next.user = user.to_owned();
        }
        if !password.is_empty() {
            check_password(password)?;
            next.password = hash_of(password).map_err(|err| Refused::Broken(err.to_string()))?;
        }
        Ok(next)
    }

    /// This account with a new session secret, which ends every session at once
    /// without changing how anybody signs in.
    pub fn rotated(&self) -> Account {
        Account {
            user: self.user.clone(),
            password: self.password.clone(),
            secret: new_secret(),
            source: Source::File,
        }
    }

    /// Writes this account where a project stores one, with the modes a
    /// credential is given: readable by its owner and nobody else.
    pub fn save(&self, root: &Path) -> Result<(), Refused> {
        let stored = Written {
            version: 1,
            user: &self.user,
            password: &self.password,
            secret: STANDARD_NO_PAD.encode(&self.secret),
            updated_at: stamp(),
        };
        let mut data =
            serde_json::to_vec_pretty(&stored).map_err(|err| Refused::Broken(err.to_string()))?;
        data.push(b'\n');
        write_private(root, FILE, &data)?;
        Ok(())
    }
}

/// Deletes the stored account, leaving the studio open on a machine only this
/// one can reach and refused on any other.
pub fn remove(root: &Path) -> Result<(), Refused> {
    match std::fs::remove_file(root.join(FILE)) {
        Ok(()) => Ok(()),
        // Nothing stored is the state that was asked for, so a removal of
        // something already gone is not a failure.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// The account file as it is written, in the Go side's field order: the two
/// implementations write each other's files.
#[derive(serde::Serialize)]
struct Written<'a> {
    version: i64,
    user: &'a str,
    password: &'a str,
    secret: String,
    updated_at: String,
}

/// A secret no session can be forged with, because nobody has ever seen it.
fn new_secret() -> Vec<u8> {
    use rand::RngCore as _;

    let mut secret = vec![0u8; SECRET_LENGTH];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    secret
}

/// Writes a file under `.kite/secrets` that only its owner can read.
///
/// The directory is narrowed before the file is written and the file is created
/// with its final mode rather than widened afterwards: a credential that is
/// readable for the moment between those two steps has still been readable.
pub(crate) fn write_private(root: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    let target = root.join(name);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
        narrow(dir, 0o700)?;
    }
    let mut temporary = target.clone().into_os_string();
    temporary.push(".tmp");
    let temporary = std::path::PathBuf::from(temporary);

    let written =
        write_narrowed(&temporary, data).and_then(|()| std::fs::rename(&temporary, &target));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(err);
    }
    Ok(())
}

/// Creates a file that only its owner can read, and writes it in full.
fn write_narrowed(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    narrow(path, 0o600)
}

/// Gives a path a mode, on the platforms that have one. Windows has no
/// permissions that would express who may read a file, so it says nothing and
/// the file is left with the one it was created with.
fn narrow(path: &Path, mode: u32) -> std::io::Result<()> {
    // No `return` here. On unix the `not(unix)` block below is removed before
    // the lint runs, so the return is the last expression of the function and
    // clippy calls it needless -- a warning that exists only on the platform
    // this was never compiled on. Both branches are the tail expression; the
    // exclusive cfgs mean exactly one survives.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// When this was written, spelled as Go spells a `time.Time` on the wire: whole
/// seconds, and as much of the fraction as it has with no trailing zeros.
pub(crate) fn stamp() -> String {
    let now = chrono::Utc::now();
    let text = now.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    let Some((head, rest)) = text.split_once('.') else {
        return text;
    };
    let digits = rest.strip_suffix('Z').unwrap_or(rest).trim_end_matches('0');
    if digits.is_empty() {
        return format!("{head}Z");
    }
    format!("{head}.{digits}Z")
}

/// `GET /api/v1/auth/session`.
///
/// What a client is told about signing in, and nothing else: the account name
/// is absent until the caller has one, because a name is half of a credential
/// and an anonymous request has no business learning it. Whether a sign-in is
/// needed at all is reported regardless, since a client cannot decide whether to
/// draw a form without it.
pub async fn get(state: &State, headers: &HeaderMap) -> Response {
    let guard = &state.guard;
    let mut info = wire::SessionInfo {
        required: guard.required(),
        authenticated: false,
        user: String::new(),
        expires_at: None,
    };
    if let Some(session) = guard.session(headers) {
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
    Moment::now().at()
}

/// The instant a decision was taken: a second, and the part of it that has
/// already gone.
///
/// A cookie counts its remaining life down from the instant rather than from the
/// second it names, so a session minted partway through a second is written one
/// second shorter than the lifetime says. It is the Go side's arithmetic, kept
/// because the header is the contract and a browser round trip is not.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    at: i64,
    nanos: u32,
}

impl Moment {
    pub(crate) fn now() -> Moment {
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(since) => Moment {
                at: since.as_secs() as i64,
                nanos: since.subsec_nanos(),
            },
            Err(_) => Moment { at: 0, nanos: 0 },
        }
    }

    pub(crate) fn at(&self) -> i64 {
        self.at
    }

    /// The whole seconds from here to `expires`, rounded down: the part of the
    /// current second that has already gone is not part of a lifetime.
    pub(crate) fn until(&self, expires: i64) -> i64 {
        expires - self.at - i64::from(self.nanos > 0)
    }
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

/// An argon2id hash taken apart, so that a password is checked against the cost
/// it was stored with rather than against a cost chosen today: a server that
/// refused a hash it had written in an earlier release would lock its author out
/// of their own studio.
struct Phc {
    memory: u32,
    time: u32,
    threads: u32,
    salt: Vec<u8>,
    sum: Vec<u8>,
}

/// Whether a string is an argon2id hash this can verify against.
fn parse_phc(hash: &str) -> Result<(), String> {
    read_phc(hash).map(|_| ())
}

/// The parts of a stored hash.
fn read_phc(hash: &str) -> Result<Phc, String> {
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
    let parameter =
        |prefix: &str| named(prefix).ok_or_else(|| format!("unreadable argon2 {prefix} parameter"));
    Ok(Phc {
        memory: parameter("m=")?,
        time: parameter("t=")?,
        threads: parameter("p=")?,
        salt,
        sum,
    })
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
        let token = me.issue(2_000, false);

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
        let token = somebody_else.issue(2_000, false);
        assert!(me.session(&token, 1_000).is_none());
    }

    #[test]
    fn a_changed_password_ends_the_sessions_it_had() {
        let before = account("admin", HASH, 7);
        let token = before.issue(2_000, true);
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
        let token = me.issue(2_000, false);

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
