//! The first run of a folder that holds no site yet.
//!
//! `kite init` asks its questions in the terminal it was started from. This is
//! the same questions in a browser, for the case the terminal cannot serve: a
//! folder somebody opened a checkout into and would rather describe by typing
//! into a form, and -- the case that brought this here -- a `kite serve --write`
//! that finds nothing to serve and can say so by offering to make one.
//!
//! It answers three endpoints and the admin's own files, and refuses everything
//! else with the reason: there is no site behind this address yet, so there is
//! nothing for any other endpoint to be about. That is why this is a server of
//! its own rather than a mode of the real one -- the real one is opened from a
//! project, and the point of this one is that there is no project.
//!
//! It ends by writing the project and returning, so the caller can serve what
//! the answers made. The browser that filled the form is not moved: it is
//! already on the address it created the site at.
//!
//! Two things are deliberately not here. There is no account: the studio of a
//! folder being started from scratch is on this machine only, and the address
//! is refused unless it is. And there is no file to write the answers to
//! before the project exists, so the whole project is written at once from
//! [crate::init]'s plan -- the same plan `kite init` uses, because a project
//! made in a browser and one made in a terminal should be the same project.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{any, get};

use crate::api;
use crate::init;
use crate::wire;

/// What a form with nothing filled in starts from.
///
/// The address is this machine's, because that is where the site is being
/// made; the language is the one the form is in and not the machine's locale,
/// the way `kite init` keeps a locale out of a project's identity.
const STARTING_BASE_URL: &str = "http://localhost:1717";

/// Runs the flow and answers whether a site was created.
///
/// `false` is not a failure: it is a folder somebody stopped filling the form
/// in and asked the server to stop, which is an ordinary way to leave.
pub async fn run(root: &Path, addr: &str, port: u16, open: bool) -> anyhow::Result<bool> {
    let created = Created::new(root);
    let listener = tokio::net::TcpListener::bind((addr, port)).await?;
    let local = listener.local_addr()?;
    let at = format!("http://{}", crate::serve::told_where(addr, local.port()));

    // Printed before the socket is answered, so that the address a person is
    // told to visit is one that already works. The shape is
    // `kite init`'s own report of itself: where to go, what is missing, and
    // how to leave.
    println!();
    println!("  {at}");
    println!();
    println!("  there is no site in this folder yet; create one in the browser:");
    println!();
    println!("    {at}/admin/");
    println!();
    println!("  press ctrl-c to stop");
    println!();
    if open {
        crate::serve::open_browser(&format!("{at}/admin/"));
    }

    let served = served(listener, created.clone());
    served.await;

    if !created.exists() {
        return Ok(false);
    }
    println!("  created the site in {}", root.display());
    Ok(true)
}

/// Answers the form on an already-bound address, and returns once the site
/// exists.
///
/// Separated from [run] so that a test can bind its own port -- and therefore
/// know it -- rather than reading the address out of the banner.
async fn served(listener: tokio::net::TcpListener, created: Created) {
    // Shutdown is graceful and happens on the one thing that ends the flow: the
    // project having been written. That also waits for the answer to the
    // request that wrote it, so the browser that filled the form is told the
    // site exists before the address is torn down under it.
    //
    // Ctrl-c is not a second way out of here. It is a way out of the process:
    // the listener is closed when the process ends, and there is nothing to
    // clean up in between -- nothing has been written yet.
    let _ = axum::serve(listener, router(created.clone()))
        .with_graceful_shutdown(async move { created.answered().await })
        .await;
}

/// The half of a flow the handlers share: whether the site has been written.
///
/// The mutex is held across the write itself rather than only around the flag,
/// because the question it answers is "has this already happened": two forms
/// posted at the same moment would otherwise both write a project into the same
/// folder, and the second one would be reported as the result.
#[derive(Clone)]
struct Created {
    inner: Arc<Inner>,
}

struct Inner {
    root: PathBuf,
    done: tokio::sync::Mutex<bool>,
    written: tokio::sync::Notify,
}

impl Created {
    fn new(root: &Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                root: root.to_path_buf(),
                done: tokio::sync::Mutex::new(false),
                written: tokio::sync::Notify::new(),
            }),
        }
    }

    fn exists(&self) -> bool {
        self.inner.done.try_lock().is_ok_and(|done| *done)
    }

    async fn answered(&self) {
        self.inner.written.notified().await;
    }

    /// Writes the project the form describes.
    ///
    /// The validation happens before this is called, so a refusal here is the
    /// disk's: a folder that will not take a file, a path that is a file
    /// already. Nothing is written twice, and a second form gets the conflict.
    async fn write(&self, plan: &init::Plan) -> Result<Vec<String>, ()> {
        let mut done = self.inner.done.lock().await;
        if *done {
            return Err(());
        }
        match init::scaffold(plan) {
            Ok(created) => {
                *done = true;
                self.inner.written.notify_waiters();
                Ok(created)
            }
            Err(err) => {
                eprintln!("  the site could not be written: {err:#}");
                Err(())
            }
        }
    }
}

fn router(created: Created) -> Router {
    let answer_get = {
        let created = created.clone();
        get(move || {
            let created = created.clone();
            async move { state_handler(&created).await }
        })
    };
    let answer_post = {
        let created = created.clone();
        axum::routing::post(move |headers: HeaderMap, body: Body| {
            let created = created.clone();
            async move { write_handler(&created, &headers, body).await }
        })
    };
    Router::new()
        .route("/api/v1/setup", answer_get.post(answer_post))
        .route(
            "/api/v1/auth/session",
            get(|| async {
                // No session, and nothing to have one of yet. The studio reads
                // this before anything else and is sent to setup by it.
                answer(&wire::SessionInfo {
                    required: false,
                    ..wire::SessionInfo::default()
                })
            }),
        )
        .route(
            "/api/v1/openapi.json",
            get(|| async {
                api::fail(
                    StatusCode::NOT_IMPLEMENTED,
                    "internal",
                    "not ported yet: GET /api/v1/openapi.json",
                )
            }),
        )
        // Everything else under the API says which server this is rather than
        // pretending to be a real one with nothing in it.
        .route("/api/v1/{*rest}", any(not_yet))
        .merge(crate::web::router())
        // And everything that is neither: a person who typed the bare address
        // is sent to the form, which is the only thing on this server to look
        // at.
        .fallback(any(at_the_studio))
}

/// `GET /api/v1/setup`: a form that describes the site.
async fn state_handler(_created: &Created) -> Response {
    answer(&wire::SetupState {
        required: true,
        site: Some(wire::SiteSettings {
            base_url: STARTING_BASE_URL.to_owned(),
            ..wire::SiteSettings::default()
        }),
        // No account is asked for here, and the length that would be checked
        // is absent because there is no password field to check it against.
        user: String::new(),
        min_password_length: 0,
        new_site: true,
    })
}

/// `POST /api/v1/setup`: writes the site the form describes.
async fn write_handler(created: &Created, _headers: &HeaderMap, body: Body) -> Response {
    let request: Form = match api::read(body).await {
        Ok(request) => request,
        Err(response) => return *response,
    };
    let site = &request.site;
    // The settings page's own checks, in the order it runs them, because these
    // answers are written straight into the configuration file and a value it
    // would refuse there is not one to start a project with.
    if let Err((path, problem)) = crate::setup::described_values(site) {
        return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", &path, &problem);
    }

    let plan = init::Plan::described(
        created.inner.root.clone(),
        &site.title,
        &site.description,
        &site.base_url,
        &site.language,
        &site.author,
    );
    if created.write(&plan).await.is_err() {
        return api::fail(
            StatusCode::CONFLICT,
            "already_set_up",
            "this site has already been created; reload the page",
        );
    }
    // No account yet, and none asked for: the studio of a new site on this
    // machine is open, and the page reloads into it.
    answer(&wire::SessionInfo {
        required: false,
        ..wire::SessionInfo::default()
    })
}

/// Where the studio lives, and where the bare address is sent.
async fn at_the_studio() -> Response {
    let mut response = Response::new(Body::from("<a href=\"/admin/\">Found</a>.\n\n"));
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::LOCATION,
        axum::http::HeaderValue::from_static("/admin/"),
    );
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

/// The refusal every other address gets.
async fn not_yet() -> Response {
    api::fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "setup_required",
        "there is no site in this folder yet; create it first",
    )
}

fn answer<T: serde::Serialize>(state: &T) -> Response {
    match api::succeed(state) {
        Ok(response) => response,
        Err(err) => api::fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &err.to_string(),
        ),
    }
}

/// What the form sends back.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Form {
    site: wire::SiteSettings,
}

/// Whether a folder holds nothing but dotfiles, which is what "empty" means
/// before a project is written into it.
///
/// Dotfiles are allowed because the tools that make a folder (`git clone` into
/// an empty repository, an editor's session directory) leave them, and refusing
/// a folder because of a `.git` would refuse the most ordinary way to arrive
/// here.
pub fn empty(dir: &Path) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        if !name.to_string_lossy().starts_with('.') {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_project_in_it_is_not_empty() {
        let at =
            std::env::temp_dir().join(format!("kite-first-site-not-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a temporary folder");
        std::fs::write(at.join("kite.yaml"), "site:\n  title: Kite\n")
            .expect("a file to hold the folder open");
        assert!(!empty(&at).expect("a readable folder"));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn dotfiles_do_not_make_a_folder_occupied() {
        let at =
            std::env::temp_dir().join(format!("kite-first-site-dotfiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(at.join(".git")).expect("a temporary folder");
        assert!(empty(&at).expect("a readable folder"));
        let _ = std::fs::remove_dir_all(&at);
    }

    /// One request, written by hand: the fewest things a test needs to be a
    /// real client. Returns the status, and the body after the blank line.
    fn ask(port: u16, method: &str, path: &str, body: &str) -> (u16, String) {
        use std::io::{Read, Write};
        let mut stream =
            std::net::TcpStream::connect(("127.0.0.1", port)).expect("the server to be listening");
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: \
             application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(request.as_bytes())
            .expect("the request to be sent");
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .expect("the whole answer to arrive");
        let (head, body) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .expect("a status line");
        (status, body.to_owned())
    }

    // The whole flow over a real socket: a folder with nothing in it becomes a
    // project when the form is filled in, and the server stops by itself once
    // there is something to serve.
    #[tokio::test]
    async fn a_form_over_a_real_socket_makes_a_site() {
        let at = std::env::temp_dir().join(format!("kite-first-site-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a temporary folder");

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("an address to listen on");
        let port = listener.local_addr().expect("a port").port();
        let created = Created::new(&at);
        let serving = tokio::spawn(served(listener, created.clone()));

        // The form is there, and says the site is the thing being made.
        let asked = tokio::task::spawn_blocking(move || ask(port, "GET", "/api/v1/setup", ""))
            .await
            .expect("the client to run");
        assert_eq!(asked.0, 200);
        assert!(
            asked.1.contains("\"new_site\":true"),
            "the form should say what it makes: {}",
            asked.1
        );

        // Everything else says the site is not there yet, which is the truth
        // rather than an empty success.
        let other = tokio::task::spawn_blocking(move || ask(port, "GET", "/api/v1/contents", ""))
            .await
            .expect("the client to run");
        assert_eq!(other.0, 503);

        // A form with a bad field is refused, and nothing is written.
        let refused = tokio::task::spawn_blocking(move || {
            ask(
                port,
                "POST",
                "/api/v1/setup",
                "{\"site\":{\"title\":\"\",\"base_url\":\"https://example.test\",\
                 \"language\":\"en\"}}",
            )
        })
        .await
        .expect("the client to run");
        assert_eq!(refused.0, 400);
        assert!(
            !at.join(kite_site::config::NAME).exists(),
            "a refused form should write nothing"
        );

        // And a form with the answers in it writes the project.
        let answered = tokio::task::spawn_blocking(move || {
            ask(
                port,
                "POST",
                "/api/v1/setup",
                "{\"site\":{\"title\":\"Made In A Test\",\
                 \"description\":\"What it is about\",\"base_url\":\"https://example.test\",\
                 \"language\":\"en\",\"author\":\"Ada\"}}",
            )
        })
        .await
        .expect("the client to run");
        assert_eq!(answered.0, 200);

        // The server stops by itself now that there is a site to serve.
        tokio::time::timeout(std::time::Duration::from_secs(10), serving)
            .await
            .expect("the flow to end by itself")
            .expect("the flow not to panic");
        assert!(created.exists());

        let config = kite_site::config::load(&at).expect("the reader to accept it");
        assert_eq!(config.site.title, "Made In A Test");
        assert_eq!(config.site.description, "What it is about");
        assert_eq!(config.site.author, "Ada");
        let _ = std::fs::remove_dir_all(&at);
    }
}
