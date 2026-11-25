//! The account in front of a running server, and the sessions it hands out.
//!
//! This is the half that changes what a server will accept: a password check, a
//! cookie, a limit on how often a guess may be wrong. Reading a session is in
//! `auth` beside the token format; this is everything that mints one, so that a
//! server that has never signed anybody in is a server with no mint in it at
//! all.
//!
//! The state is shared behind an `Arc` rather than held in a `static`: there is
//! one guard per server, and a test that starts two of them has two, which is
//! also what makes the account something a server can be handed rather than
//! something it discovers.

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use super::{
    Account, COOKIE_NAME, Moment, REMEMBER_LIFETIME, Refused, SESSION_LIFETIME, Session, now,
};

/// A session that has just been minted, and the cookie that carries it.
pub struct Issued {
    pub token: String,
    pub session: Session,
    /// When the decision to sign in was taken, which is what the cookie's
    /// remaining life is counted from.
    at: Moment,
}

impl Issued {
    /// The `Set-Cookie` header for this session.
    ///
    /// A session that was not asked to be remembered has no `Expires` and no
    /// `Max-Age`: it lasts as long as the browser window does, which is what
    /// somebody signing in on a shared machine is asking for. One that was
    /// remembered says when it ends, so the browser can keep it on disk.
    pub fn cookie(&self, secure: bool) -> String {
        let mut text = format!("{COOKIE_NAME}={}; Path=/", self.token);
        if self.session.remember {
            text.push_str(&format!(
                "; Expires={}; Max-Age={}",
                http_date(self.session.expires),
                self.at.until(self.session.expires)
            ));
        }
        text.push_str("; HttpOnly");
        if secure {
            text.push_str("; Secure");
        }
        text.push_str("; SameSite=Lax");
        text
    }
}

/// A cookie that tells the browser to forget the session it has.
///
/// The date is the second after the epoch rather than the epoch itself, because
/// that is what the Go side writes, and a browser reading `Max-Age=0` does not
/// care either way.
pub fn cleared_cookie(secure: bool) -> String {
    let mut text = format!(
        "{COOKIE_NAME}=; Path=/; Expires={}; Max-Age=0; HttpOnly",
        http_date(1)
    );
    if secure {
        text.push_str("; Secure");
    }
    text.push_str("; SameSite=Lax");
    text
}

/// Why no session was handed out.
#[derive(Debug)]
pub enum SignIn {
    /// The name or the password is wrong, in one answer for both: telling them
    /// apart would turn the form into a way to ask whether an account exists.
    Wrong,
    /// There have been too many failures; this is how long is left.
    Later(Duration),
    /// There is no account to sign in to.
    Open,
    /// The account is there and the session could not be made.
    Broken(Refused),
}

/// The account a server guards, and the record of how often it was guessed at.
pub struct Guard {
    account: RwLock<Option<Arc<Account>>>,
    attempts: Mutex<Throttle>,
    /// Held across a password check, because argon2 wants 64 MiB and a burst of
    /// sign-ins would otherwise be a way to make the server swap.
    verifying: tokio::sync::Mutex<()>,
}

impl Guard {
    /// A guard over an account, or over nothing for a studio that is open.
    pub fn new(account: Option<Account>) -> Arc<Guard> {
        Arc::new(Guard {
            account: RwLock::new(account.map(Arc::new)),
            attempts: Mutex::new(Throttle::default()),
            verifying: tokio::sync::Mutex::new(()),
        })
    }

    /// Whether requests have to be signed in.
    pub fn required(&self) -> bool {
        self.current().is_some()
    }

    /// The account in use, or nothing for an open server. It is what a change
    /// names as the one it expects to replace.
    pub fn current(&self) -> Option<Arc<Account>> {
        self.account
            .read()
            .map(|slot| slot.clone())
            .unwrap_or_default()
    }

    /// The session a request carries, if it carries one this account signed.
    pub fn session(&self, headers: &HeaderMap) -> Option<Session> {
        let account = self.current()?;
        let token = super::cookie(headers, COOKIE_NAME)?;
        account.session(token, now())
    }

    /// Puts the first account in front of a server that had none.
    pub fn adopt(&self, account: Account) -> Result<Arc<Account>, Refused> {
        let mut slot = self
            .account
            .write()
            .map_err(|_| Refused::Broken("the account lock was poisoned".into()))?;
        if slot.is_some() {
            return Err(Refused::Changed);
        }
        let account = Arc::new(account);
        *slot = Some(account.clone());
        Ok(account)
    }

    /// Swaps the account in use, provided it is still the one the caller
    /// confirmed. Nothing leaves the server open.
    pub fn replace(
        &self,
        old: &Arc<Account>,
        next: Option<Account>,
    ) -> Result<Option<Arc<Account>>, Refused> {
        let mut slot = self
            .account
            .write()
            .map_err(|_| Refused::Broken("the account lock was poisoned".into()))?;
        match slot.as_ref() {
            Some(current) if Arc::ptr_eq(current, old) => {
                *slot = next.map(Arc::new);
                Ok(slot.clone())
            }
            _ => Err(Refused::Changed),
        }
    }

    /// Checks a name and a password, and mints a session when they are right.
    ///
    /// A failure is counted from the moment the check is known to be wrong: a
    /// verification takes long enough that timing it from before would spend the
    /// first delay on the server's own work.
    pub async fn sign_in(
        &self,
        user: &str,
        password: &str,
        remember: bool,
    ) -> Result<Issued, SignIn> {
        let account = self.current().ok_or(SignIn::Open)?;
        let at = Moment::now();
        self.throttled()?;

        if !self.verify(&account, user, password).await {
            self.refuse();
            return Err(SignIn::Wrong);
        }
        let lifetime = if remember {
            REMEMBER_LIFETIME
        } else {
            SESSION_LIFETIME
        };
        let issued = issue(&account, at, at.at() + lifetime, remember);
        self.accept();
        Ok(issued)
    }

    /// Checks the password of the account in use, and returns that account.
    ///
    /// For a change that has to need more than a session: whoever sits down at a
    /// signed-in browser may use the studio, but must not be able to lock its
    /// owner out of it. A wrong password counts against the same allowance as a
    /// wrong sign-in, so this is not a second door to guess at.
    pub async fn confirm(&self, password: &str) -> Result<Arc<Account>, SignIn> {
        let account = self.current().ok_or(SignIn::Open)?;
        self.throttled()?;
        // The name is not what is being confirmed, so it is handed over rather
        // than read back: an account always agrees with its own name, and a
        // wrong one is not the mistake this is looking for.
        if !self.verify(&account, account.user(), password).await {
            self.refuse();
            return Err(SignIn::Wrong);
        }
        self.accept();
        Ok(account)
    }

    /// A session for a caller that has just proved itself some other way, such
    /// as the first-run setup, which made the account a moment ago.
    pub fn start(&self) -> Result<Issued, SignIn> {
        let account = self.current().ok_or(SignIn::Open)?;
        let at = Moment::now();
        Ok(issue(&account, at, at.at() + SESSION_LIFETIME, false))
    }

    /// The same session again under the account now in use, running out when it
    /// did and kept as it was.
    ///
    /// Changing the name or password, or the secret, ends every session, the one
    /// that asked for the change included. This is how the browser that made the
    /// change stays signed in while every other one does not.
    pub fn renew(&self, session: &Session) -> Result<Issued, SignIn> {
        let account = self.current().ok_or(SignIn::Open)?;
        Ok(issue(
            &account,
            Moment::now(),
            session.expires,
            session.remember,
        ))
    }

    /// Whether an attempt may be made now, or how long is left before one may.
    fn throttled(&self) -> Result<(), SignIn> {
        let attempts = self
            .attempts
            .lock()
            .map_err(|_| SignIn::Broken(Refused::Broken("the attempt lock was poisoned".into())))?;
        match attempts.wait() {
            Some(wait) => Err(SignIn::Later(wait)),
            None => Ok(()),
        }
    }

    /// Counts an attempt that failed.
    fn refuse(&self) {
        if let Ok(mut attempts) = self.attempts.lock() {
            attempts.refused();
        }
    }

    /// Forgets the failures, so that one success costs the next attempt nothing.
    fn accept(&self) {
        if let Ok(mut attempts) = self.attempts.lock() {
            attempts.accepted();
        }
    }

    /// Whether a name and password match, one verification at a time.
    async fn verify(&self, account: &Arc<Account>, user: &str, password: &str) -> bool {
        let verifying = self.verifying.lock().await;
        let account = account.clone();
        let (user, password) = (user.to_owned(), password.to_owned());
        // Argon2 is deliberately expensive and would otherwise hold a worker
        // thread of the runtime for a tenth of a second at a time.
        let answer = tokio::task::spawn_blocking(move || account.verify(&user, &password))
            .await
            .unwrap_or(false);
        drop(verifying);
        answer
    }
}

/// A token for a session that runs out at `expires`, taken at `at`.
fn issue(account: &Account, at: Moment, expires: i64, remember: bool) -> Issued {
    Issued {
        token: account.issue(expires, remember),
        session: Session {
            user: account.user().to_owned(),
            expires,
            remember,
        },
        at,
    }
}

/// A moment as an HTTP date, which is what a cookie's `Expires` is.
///
/// Always in GMT and always in English, because that is what the header is
/// defined to be: a browser in another language still reads the same cookie.
fn http_date(unix: i64) -> String {
    match chrono::DateTime::from_timestamp(unix, 0) {
        Some(at) => at.format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
        // Beyond the range a date can be written in. Nothing can have issued a
        // session there, and the epoch is the one date every browser agrees is
        // in the past.
        None => "Thu, 01 Jan 1970 00:00:00 GMT".to_owned(),
    }
}

/// Whether the request reached us over TLS, or over something that terminated
/// it in front of us.
pub fn secure(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("https"))
}

/// How many failures in a row are free, and how long the wait after them may
/// grow.
const FREE_ATTEMPTS: i64 = 5;
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// Slows down repeated failures against a secret.
#[derive(Default)]
struct Throttle {
    failures: i64,
    blocked: Option<Instant>,
}

impl Throttle {
    /// How long a refused attempt has left, or nothing when one may proceed.
    fn wait(&self) -> Option<Duration> {
        let at = self.blocked?;
        let left = at.saturating_duration_since(Instant::now());
        (left > Duration::ZERO).then_some(left)
    }

    /// Records a failed attempt, which is what lengthens the next wait.
    fn refused(&mut self) {
        self.failures += 1;
        let over = self.failures - FREE_ATTEMPTS;
        if over <= 0 {
            return;
        }
        // Doubling, up to a point where the wait is longer than the patience of
        // anybody typing a password they know.
        let delay = Duration::from_secs(1u64 << (over - 1).min(10) as u32).min(MAX_BACKOFF);
        self.blocked = Some(Instant::now() + delay);
    }

    /// Forgets the record.
    fn accepted(&mut self) {
        self.failures = 0;
        self.blocked = None;
    }
}

/// A wait in whole seconds, never less than one: what a client is told to wait
/// for and what it is asked to wait for have to be the same number.
pub fn seconds(wait: Duration) -> i64 {
    (wait.as_millis().div_ceil(1_000) as i64).max(1)
}

/// A wait, spelled as the Go side spells a duration: the largest unit that fits,
/// and no fraction.
///
/// Only whole seconds reach here, because the wait is a doubling count of them.
pub fn spoken(wait: Duration) -> String {
    let seconds = seconds(wait);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    format!("{}m{}s", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_wrong_guesses_are_free_and_the_sixth_waits() {
        let mut throttle = Throttle::default();
        for _ in 0..FREE_ATTEMPTS {
            throttle.refused();
            assert!(throttle.wait().is_none(), "a free attempt was throttled");
        }
        throttle.refused();
        let wait = throttle.wait().expect("the sixth attempt waits");
        assert!(wait > Duration::from_millis(900), "{wait:?}");

        // A success clears the record, so one more mistake costs nothing.
        throttle.accepted();
        assert!(throttle.wait().is_none());
        throttle.refused();
        assert_eq!(throttle.failures, 1);
    }

    #[test]
    fn the_wait_a_client_is_told_is_whole_seconds() {
        assert_eq!(spoken(Duration::from_millis(999)), "1s");
        assert_eq!(spoken(Duration::from_secs(4)), "4s");
        assert_eq!(spoken(Duration::from_secs(300)), "5m0s");
    }

    #[test]
    fn an_http_date_is_english_and_in_gmt() {
        assert_eq!(http_date(1), "Thu, 01 Jan 1970 00:00:01 GMT");
        // Both ends of the window the Go side's cookie was measured over: the
        // moment a session was granted, and thirty days later.
        assert_eq!(http_date(1_800_000_000), "Fri, 15 Jan 2027 08:00:00 GMT");
        assert_eq!(http_date(1_802_592_000), "Sun, 14 Feb 2027 08:00:00 GMT");
    }

    #[test]
    fn a_remembered_session_says_when_it_ends_and_a_plain_one_does_not() {
        let plain = Issued {
            token: "tok".to_owned(),
            session: Session {
                user: "admin".to_owned(),
                expires: 1_800_043_200,
                remember: false,
            },
            at: Moment {
                at: 1_800_000_000,
                nanos: 0,
            },
        };
        assert_eq!(
            plain.cookie(false),
            "kite_session=tok; Path=/; HttpOnly; SameSite=Lax"
        );

        let kept = Issued {
            token: plain.token,
            session: Session {
                expires: 1_802_592_000,
                remember: true,
                ..plain.session
            },
            // The same moment the Go side's cookie was measured at, so this
            // line is the four fields of `http.Cookie.String()` verbatim.
            at: Moment {
                at: 1_800_000_000,
                nanos: 0,
            },
        };
        assert_eq!(
            kept.cookie(true),
            "kite_session=tok; Path=/; Expires=Sun, 14 Feb 2027 08:00:00 GMT; \
             Max-Age=2592000; HttpOnly; Secure; SameSite=Lax"
        );

        // A session granted part of the way through a second is written a second
        // short, because the cookie counts down from the instant rather than from
        // the second the instant is in -- which is what the Go side does.
        let partway = Issued {
            at: Moment {
                at: 1_800_000_000,
                nanos: 400_000_000,
            },
            ..kept
        };
        assert_eq!(
            partway.cookie(true),
            "kite_session=tok; Path=/; Expires=Sun, 14 Feb 2027 08:00:00 GMT; \
             Max-Age=2591999; HttpOnly; Secure; SameSite=Lax"
        );
    }

    #[test]
    fn signing_out_is_a_cookie_that_has_already_ended() {
        assert_eq!(
            cleared_cookie(false),
            "kite_session=; Path=/; Expires=Thu, 01 Jan 1970 00:00:01 GMT; \
             Max-Age=0; HttpOnly; SameSite=Lax"
        );
    }
}
