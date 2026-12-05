//! Telling an open page that the site changed under it.
//!
//! A preview is watched in a browser, and a browser does not read the terminal a
//! rebuild writes to. Without this the author saves a post, looks at the page,
//! and sees the page as it was until they press reload -- which is a studio that
//! is wrong about the one thing an author is doing.
//!
//! Server-sent events rather than a socket, which is what the Go side chose for
//! the same reasons: the traffic is one way, the browser reconnects on its own,
//! and there is no handshake to get wrong. The script that listens is injected
//! into served pages, and the pages a build wrote keep their bytes until the
//! build replaces them.
//!
//! **The injected script is the one thing a served page carries that a built one
//! does not**, so it is switchable: with it off, a served page is the built file
//! byte for byte, which is what the parity tests rely on.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Bytes;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Where a page subscribes to rebuild notifications.
pub const PATH: &str = "/_kite/reload";

/// How often an idle stream says it is still there.
///
/// A comment, which is what a stream may carry that no listener sees: it exists
/// to keep a proxy from closing a connection that has been quiet for longer than
/// the proxy's idea of idle. Go's number.
const PING: std::time::Duration = std::time::Duration::from_secs(25);

/// The generation a page that loads now is greeted with.
///
/// A page that reconnects after a rebuild missed while it was away would
/// otherwise wait for the next change to reload, showing the author a page that
/// is one edit behind. The generation is what it compares against.
#[derive(Debug, Default)]
pub struct Hub {
    clients: std::sync::Mutex<Clients>,
}

#[derive(Debug, Default)]
struct Clients {
    /// One slot per open page, in arrival order.
    waiting: Vec<Option<tokio::sync::mpsc::Sender<()>>>,
    /// How many changes this server has announced.
    generation: u64,
}

impl Hub {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self::default())
    }

    /// Wakes every open page.
    ///
    /// A page that has not drained its previous notification does not need
    /// another one, which is why the send is a try with a buffer of one.
    pub fn broadcast(&self) {
        let mut clients = self.locked();
        clients.generation += 1;
        clients.waiting.retain(|slot| {
            let Some(tx) = slot else {
                return false;
            };
            if tx.is_closed() {
                return false;
            }
            let _ = tx.try_send(());
            true
        });
    }

    fn generation(&self) -> u64 {
        self.locked().generation
    }

    fn subscribe(&self) -> tokio::sync::mpsc::Receiver<()> {
        let (sender, events) = tokio::sync::mpsc::channel(1);
        let mut clients = self.locked();
        clients
            .waiting
            .retain(|slot| slot.as_ref().is_some_and(|tx| !tx.is_closed()));
        clients.waiting.push(Some(sender));
        events
    }

    /// A mutex is not poisoned by a panic that happened while the hub was held:
    /// the worst a panic here leaves is a slot nobody drains, and refusing to
    /// reload a page over that would be worse than the panic.
    fn locked(&self) -> std::sync::MutexGuard<'_, Clients> {
        self.clients.lock().unwrap_or_else(|held| held.into_inner())
    }
}

/// The stream of change notifications, as one open page sees it.
pub async fn stream(hub: std::sync::Arc<Hub>) -> Response {
    // Said first, so that a page which reconnects after a change it missed can
    // tell by the number rather than by waiting for the next one. Read before
    // the subscription is handed to the stream, or a change that arrives
    // meanwhile would be greeted with the number that change produced and then
    // announced again.
    let greeting = hub.generation();
    let events = hub.subscribe();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONNECTION, "keep-alive"),
        ],
        axum::body::Body::from_stream(Events {
            greeting: Some(format!("event: hello\ndata: {greeting}\n\n").into_bytes()),
            events,
            hub,
            ping: Box::pin(tokio::time::sleep(PING)),
        }),
    )
        .into_response()
}

/// One page's notification stream, as axum's body takes it.
///
/// The channel is moved in, so the slot it holds is freed when the page goes
/// away: a stream that is dropped is a page that closed its tab, and the hub is
/// told by the drop rather than by an error on the next write.
struct Events {
    /// The greeting, until it has been sent.
    greeting: Option<Vec<u8>>,
    events: tokio::sync::mpsc::Receiver<()>,
    hub: std::sync::Arc<Hub>,
    /// Timer for the next idle comment, owned by the stream so dropping the
    /// connection cancels the timer cleanly without spawning detached tasks.
    ping: Pin<Box<tokio::time::Sleep>>,
}

impl futures_core::Stream for Events {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(greeting) = self.greeting.take() {
            return Poll::Ready(Some(Ok(Bytes::from(greeting))));
        }
        match self.events.poll_recv(cx) {
            // The other end is gone, which is the rebuild loop having stopped;
            // there is nothing more to say, and ending the stream is what tells
            // the browser to reconnect once the server is back.
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Ready(Some(())) => {
                // It names the generation the reloaded page will be greeted
                // with, which is how that page knows it is not behind.
                let generation = self.hub.generation();
                self.ping.as_mut().reset(tokio::time::Instant::now() + PING);
                Poll::Ready(Some(Ok(format!("event: reload\ndata: {generation}\n\n")
                    .into_bytes()
                    .into())))
            }
            Poll::Pending => {
                if self.ping.as_mut().poll(cx).is_ready() {
                    self.ping.as_mut().reset(tokio::time::Instant::now() + PING);
                    Poll::Ready(Some(Ok(Bytes::from_static(b": ping\n\n"))))
                } else {
                    Poll::Pending
                }
            }
        }
    }
}

/// Puts the reload script, and any banner about unindexed files, just before the
/// document's body ends -- or after it, when there is no body tag to aim at.
///
/// A page is a document written by somebody else, so this edits bytes rather
/// than a tree: the last `</body>` is where a script belongs, and a document with
/// none gets one appended, which a browser reads the same way.
pub fn inject(page: Vec<u8>, problems: &[String]) -> Vec<u8> {
    let mut extra = String::new();
    if !problems.is_empty() {
        extra.push_str(&banner(problems));
    }
    extra.push_str(&SCRIPT.replace("{PATH}", PATH));

    let extra = extra.into_bytes();
    // Uppercase is the same tag to a parser, and a document written by hand is
    // as likely to use one as the other.
    for marker in [&b"</body>"[..], &b"</BODY>"[..]] {
        if let Some(at) = rfind(&page, marker) {
            let mut out = Vec::with_capacity(page.len() + extra.len());
            out.extend_from_slice(&page[..at]);
            out.extend_from_slice(&extra);
            out.extend_from_slice(&page[at..]);
            return out;
        }
    }
    let mut out = page;
    out.extend_from_slice(&extra);
    out
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

/// Shows what the index refused to load.
///
/// The indexer reports these rather than repairing them, which is right: only
/// the author knows what a broken file was meant to say. But a preview is watched
/// in a browser, not in a terminal, and a warning nobody reads is the same as no
/// warning. A file that silently fails to appear is the worst outcome, because
/// nothing tells the author where to look.
fn banner(problems: &[String]) -> String {
    let mut items = String::new();
    for problem in problems {
        items.push_str(&format!(
            "<div style=\"margin-top:4px;opacity:.9\">{}</div>",
            escape(problem)
        ));
    }
    format!(
        "<div style=\"position:fixed;left:0;right:0;bottom:0;z-index:2147483647;\
         font:13px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;\
         background:#7f1d1d;color:#fee2e2;padding:10px 14px;\
         box-shadow:0 -1px 0 rgba(0,0,0,.25);max-height:40vh;overflow:auto\">\
         <strong style=\"color:#fff\">{} file(s) not indexed</strong>{items}</div>",
        problems.len()
    )
}

/// The five characters an HTML text node may not carry as they stand.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Deliberately tiny and dependency free, because it has to run on a page whose
/// own assets may be broken by the very edit that is about to be reloaded.
///
/// `{PATH}` is where the stream is, filled in by [inject] so that the path lives
/// in one place.
const SCRIPT: &str = r#"<script>
(function () {
  var es, timer, retry = 0;
  function close() {
    if (timer) { clearTimeout(timer); timer = null; }
    if (es) { es.close(); es = null; }
  }
  // The generation is stored before reloading, or the page that loads would
  // find itself behind and reload again, and again.
  function reload(gen) {
    close();
    sessionStorage.setItem("kite:gen", gen);
    location.reload();
  }
  function connect() {
    if (es || document.visibilityState === "hidden") return;
    es = new EventSource("{PATH}");
    es.addEventListener("reload", function (e) { reload(e.data); });
    es.addEventListener("hello", function (e) {
      // A generation other than ours means a change was missed while the
      // connection was down, so catch up instead of waiting for the next one.
      var seen = sessionStorage.getItem("kite:gen");
      if (seen !== null && seen !== e.data) { reload(e.data); return; }
      sessionStorage.setItem("kite:gen", e.data);
      retry = 0;
    });
    es.onerror = function () {
      close();
      if (document.visibilityState === "hidden") return;
      retry = Math.min(retry + 1, 10);
      timer = setTimeout(connect, retry * 200);
    };
  }
  // Release the HTTP/1.1 connection slot immediately on navigation or when the
  // tab goes to the background so multiple tabs never exhaust the 6-socket cap.
  document.addEventListener("visibilitychange", function () {
    if (document.visibilityState === "hidden") close();
    else connect();
  });
  window.addEventListener("pagehide", close);
  window.addEventListener("pageshow", connect);
  window.addEventListener("beforeunload", close);
  connect();
})();
</script>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_goes_inside_the_document() {
        let page = b"<html><body><p>hello</p></body></html>".to_vec();
        let text = String::from_utf8(inject(page, &[])).expect("a document");
        let script = text.find(PATH).expect("the script");
        let close = text.rfind("</body>").expect("a body");
        assert!(script < close, "the script should be inside the body");
    }

    #[test]
    fn a_document_without_a_body_still_gets_the_script() {
        let text = String::from_utf8(inject(b"<p>fragment</p>".to_vec(), &[])).expect("text");
        assert!(text.starts_with("<p>fragment</p>"));
        assert!(text.contains(PATH));
    }

    #[test]
    fn the_last_body_close_is_the_one_that_matters() {
        // A page may quote a document, and the quoted `</body>` is text rather
        // than the end of this one.
        let page = b"<p>a</p><body>x</body>".to_vec();
        let text = String::from_utf8(inject(page, &[])).expect("a document");
        let script = text.find(PATH).expect("the script");
        let close = text.rfind("</body>").expect("a body");
        assert!(script < close);
    }

    #[test]
    fn a_file_the_index_refused_is_shown_to_the_author() {
        let problems = vec!["content/posts/x.md: no title".to_owned()];
        let text = String::from_utf8(inject(b"<body></body>".to_vec(), &problems)).expect("html");
        assert!(text.contains("1 file(s) not indexed"));
        assert!(text.contains("content/posts/x.md: no title"));
        // And it is escaped: a problem is a file's own words.
        let text = String::from_utf8(inject(b"".to_vec(), &["<script>".to_owned()])).expect("html");
        assert!(!text.contains("<script><"));
        assert!(text.contains("&lt;script&gt;"));
    }

    #[test]
    fn no_problems_means_no_banner() {
        let text = String::from_utf8(inject(b"<body></body>".to_vec(), &[])).expect("html");
        assert!(!text.contains("not indexed"));
    }

    #[test]
    fn a_broadcast_is_a_generation_the_page_has_not_seen() {
        let hub = Hub::new();
        assert_eq!(hub.generation(), 0);
        hub.broadcast();
        hub.broadcast();
        assert_eq!(hub.generation(), 2);
    }

    #[test]
    fn dropped_subscribers_are_pruned_and_script_closes_on_hide() {
        let hub = Hub::new();
        for _ in 0..10 {
            let rx = hub.subscribe();
            drop(rx);
        }
        let _live = hub.subscribe();
        let count = hub.clients.lock().expect("lock").waiting.len();
        assert_eq!(count, 1, "closed subscribers must be pruned on subscribe");

        let html = String::from_utf8(inject(b"<body></body>".to_vec(), &[])).expect("html");
        assert!(html.contains("visibilitychange"));
        assert!(html.contains("pagehide"));
        assert!(html.contains("beforeunload"));
    }
}
