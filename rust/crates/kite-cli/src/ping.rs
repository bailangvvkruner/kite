//! `kite ping`: tell update services that the site has changed.
//!
//! A ping is the XML-RPC call blog engines have sent since Movable Type:
//! `weblogUpdates.ping` names a site, `weblogUpdates.extendedPing` names the
//! page that changed and the feed as well. A service such as Explore reads
//! them to fetch a site sooner than it otherwise would.
//!
//! The two halves are kept apart on purpose. What a ping *says* -- the call,
//! the method, the parameters -- is a shape somebody else's reader parses, and
//! it lives in [`say`]. What a service *answers* is somebody else's XML, and
//! reading it is [`spoken`]. The command in this file is only the part that
//! decides what to send where, and what to do with an answer.

use std::io::Read;
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use serde::Serialize;

use crate::project;

/// How long a service has to answer a ping.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How much of an answer is read: it is a few lines.
const MAX_ANSWER: u64 = 64 << 10;

/// `kite ping`: tell update services that the site has changed.
#[derive(Debug, Args)]
pub struct Ping {}

pub fn run(_cmd: Ping, json: bool) -> ExitCode {
    match ping(json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop(reason)) => {
            eprintln!("kite: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// Why a ping stopped: one sentence a shell can read.
struct Stop(String);

/// What a ping says about a site.
#[derive(Debug, Clone)]
pub struct Site {
    pub title: String,
    pub url: String,
    /// The site's feed, or empty for a site with none.
    pub feed: String,
}

impl Site {
    /// The call a ping makes: `extendedPing`, which names the feed, or the
    /// plain ping for a site with no feed to name.
    pub fn method(&self) -> &'static str {
        if self.feed.is_empty() {
            "weblogUpdates.ping"
        } else {
            "weblogUpdates.extendedPing"
        }
    }

    /// The call's parameters: the site's name and address, and for
    /// `extendedPing` the page that changed -- for a whole site, its address --
    /// and the feed.
    pub fn params(&self) -> Vec<&str> {
        if self.feed.is_empty() {
            vec![&self.title, &self.url]
        } else {
            vec![&self.title, &self.url, &self.url, &self.feed]
        }
    }
}

/// The XML-RPC call a ping sends for a site.
///
/// Written out rather than serialised from a struct: the document on the wire
/// has to be one line, because some XML-RPC readers take the text around a
/// value's `<string>` for the value itself, and it has to escape what XML
/// escapes. Both are cheaper to state than to arrange.
pub fn say(site: &Site) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<methodCall><methodName>");
    escape(&mut out, site.method());
    out.push_str("</methodName>");
    // One `<params>` around every `<param>`: Go's encoder writes the struct
    // tag `params>param` once, and a reader that met two `<params>` would take
    // the second as a sibling and lose the rest of the call.
    out.push_str("<params>");
    for p in site.params() {
        out.push_str("<param><value><string>");
        escape(&mut out, p);
        out.push_str("</string></value></param>");
    }
    out.push_str("</params>");
    out.push_str("</methodCall>\n");
    out
}

/// Writes one text value's characters, escaped as XML escapes them.
fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // A control character below 0x20 other than a tab, a newline and a
            // carriage return cannot be written in XML 1.0 at all, which is
            // why Go's encoder writes them as a numeric reference and this
            // does: a title is somebody's text, and dropping a character from
            // it would change what a service is told.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {
                out.push_str(&format!("&#{};", c as u32));
            }
            c => out.push(c),
        }
    }
}

#[derive(Debug, Serialize)]
struct Report {
    #[serde(skip_serializing_if = "String::is_empty")]
    site: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    feed: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    method: String,
    pings: Vec<PingResult>,
}

/// One service's answer, as `internal/cli/ping_cmd.go` writes it.
#[derive(Debug, Serialize)]
struct PingResult {
    endpoint: String,
    ok: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    message: String,
}

fn ping(json: bool) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;
    let project = project::Project::open(&root).map_err(|err| Stop(format!("{err:#}")))?;
    let cfg = &project.config;

    let mut report = Report {
        site: String::new(),
        feed: String::new(),
        method: String::new(),
        pings: Vec::new(),
    };

    if cfg.publish.ping.is_empty() {
        if json {
            return write_json(&report);
        }
        println!(
            "publish.ping in {} lists no update service; nothing to ping",
            kite_site::config::NAME
        );
        return Ok(());
    }

    if cfg.site.base_url.is_empty() {
        return Err(Stop(format!(
            "site.baseURL is empty, and a ping names the site by its address; set it in {} or \
             with KITE_SITE_BASEURL",
            kite_site::config::NAME
        )));
    }

    let site = Site {
        title: cfg.site.title.clone(),
        url: cfg.site.base_url.clone(),
        // A site whose build writes a feed has one to name; one that does not
        // is pinged with the plain call.
        feed: if cfg.build.feed {
            format!("{}/rss.xml", cfg.site.base_url)
        } else {
            String::new()
        },
    };
    report.site = site.url.clone();
    report.feed = site.feed.clone();
    report.method = site.method().to_owned();

    let mut failed = 0usize;
    for endpoint in &cfg.publish.ping {
        let (message, ok) = match send(endpoint, &site) {
            Ok(message) => (message, true),
            Err(err) => {
                failed += 1;
                (err, false)
            }
        };

        if !json {
            if !ok {
                eprintln!("could not ping {endpoint}: {message}");
            } else if !message.is_empty() {
                println!("pinged {endpoint}: {message}");
            } else {
                println!("pinged {endpoint}");
            }
        }

        report.pings.push(PingResult {
            endpoint: endpoint.clone(),
            ok,
            message,
        });
    }

    if json {
        write_json(&report)?;
    }
    if failed > 0 {
        return Err(Stop(format!(
            "{failed} of {} ping(s) failed",
            report.pings.len()
        )));
    }
    Ok(())
}

/// Pings one service and returns what it said.
///
/// A ping fails when the service cannot be reached within [`TIMEOUT`], answers
/// with an HTTP error or an XML-RPC fault, or reports an error of its own with
/// `flerror`.
fn send(endpoint: &str, site: &Site) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    let call = say(site);

    let response = match agent
        .post(endpoint)
        .set("Content-Type", "text/xml")
        .set("User-Agent", &format!("kite/{}", kite_core::VERSION))
        .send_string(&call)
    {
        Ok(response) => response,
        Err(ureq::Error::Status(code, response)) => {
            return Err(format!(
                "answered {}",
                status_line(code, response.status_text())
            ));
        }
        Err(ureq::Error::Transport(err)) => {
            // The address is the caller's to name; the error says it again.
            return Err(reach_message(&err));
        }
    };

    // The body is read through a limit rather than in full: a service that
    // answered with a megabyte of HTML is not one whose answer is worth
    // reading.
    let mut body = Vec::new();
    let mut reader = response.into_reader().take(MAX_ANSWER);
    reader
        .read_to_end(&mut body)
        .map_err(|err| err.to_string())?;
    spoken(&String::from_utf8_lossy(&body))
}

/// The status line a service answered with, as Go's `resp.Status` spells it:
/// a code, a space, and the reason.
fn status_line(code: u16, reason: &str) -> String {
    let reason = if reason.is_empty() {
        reason_phrase(code)
    } else {
        reason
    };
    format!("{code} {reason}").trim_end().to_owned()
}

/// Why a status is what it is, for a server that sent no reason line.
fn reason_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Request Entity Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// What a failure to reach a service was, in the words Go's `net/http` uses.
///
/// A timeout is the one failure a person can act on, so it is the one named
/// rather than passed through: "no answer within 10s" says more than a
/// library's timeout wording does.
fn reach_message(err: &ureq::Transport) -> String {
    match err.kind() {
        ureq::ErrorKind::Io => {
            let detail = err.to_string();
            if detail.contains("timed out") || detail.contains("timeout") {
                return format!("no answer within {}s", TIMEOUT.as_secs());
            }
            detail
        }
        // A timeout is reported as an IO error by ureq; the others say what
        // they are, and the caller named the address already.
        _ => err.to_string(),
    }
}

/// Makes sense of a service's answer: a struct whose `flerror` says whether
/// the ping was taken and whose `message` says why, or a fault.
///
/// This reads XML by hand rather than through a parser crate, and that is
/// deliberate: the answer is one flat document of four known members, and a
/// dependency that could parse anything at all is a larger surface than the
/// one thing it is asked to read.
pub fn spoken(answer: &str) -> Result<String, String> {
    let doc =
        Element::parse(answer).ok_or_else(|| "the answer is not an XML-RPC response".to_owned())?;
    // Go's decoder refuses a document whose root is not the response element,
    // which is what tells an unrelated XML document -- an error page, a
    // proxy's own idea of a good time -- from an answer.
    if doc.name != "methodResponse" {
        return Err("the answer is not an XML-RPC response".to_owned());
    }

    if let Some(fault) = doc.find("fault") {
        let value = fault.find("value").unwrap_or(fault);
        let code = value.member("faultCode").unwrap_or_else(|| "?".to_owned());
        let reason = value
            .member("faultString")
            .unwrap_or_else(|| "no reason given".to_owned());
        return Err(format!("fault {code}: {reason}"));
    }

    let result = doc
        .find("params")
        .and_then(|params| params.find("param"))
        .and_then(|param| param.find("value"))
        .ok_or_else(|| "the answer holds no result".to_owned())?;

    // A scalar -- `<boolean>`, `<int>`, or bare text -- is the whole answer.
    if result.find("struct").is_none() {
        return Ok(result.own_text());
    }

    let message = result.member("message").unwrap_or_default();
    match result
        .member("flerror")
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "1" | "true" => Err(if message.is_empty() {
            "the service reports an error".to_owned()
        } else {
            message
        }),
        _ => Ok(message),
    }
}

/// One element of an XML document: its name, its children, and the text that
/// was between its tags.
///
/// Attributes are dropped: an XML-RPC answer carries none that matters, and
/// keeping them would mean telling an element that had one apart from an
/// element that did not.
struct Element {
    name: String,
    text: String,
    children: Vec<Element>,
}

impl Element {
    /// Parses a document and returns its root element.
    fn parse(source: &str) -> Option<Element> {
        let bytes = source.as_bytes();
        let mut reader = Reader { bytes, at: 0 };
        // Anything before the root -- a declaration, a comment, whitespace --
        // is not part of the document's shape, and is skipped by `read_one`.
        reader.read_one()
    }

    fn find(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    /// The text this element holds directly, trimmed.
    fn own_text(&self) -> String {
        self.text.trim().to_owned()
    }

    /// The value of this element's struct member by name, empty when there is
    /// none.
    ///
    /// A member is `<member><name>k</name><value>v</value></member>`, so the
    /// value is the member's `value` child, read through whatever type tag
    /// that value is wrapped in.
    fn member(&self, name: &str) -> Option<String> {
        let structure = self.find("struct")?;
        for m in &structure.children {
            if m.name != "member" {
                continue;
            }
            let key = m.find("name").map(Element::own_text).unwrap_or_default();
            if key == name {
                let value = m.find("value")?;
                // A typed value is `<value><int>4</int></value>`; a string is
                // either `<value><string>x</string></value>` or bare text.
                if let Some(first) = value.children.first() {
                    let text = first.own_text();
                    return Some(if text.is_empty() {
                        value.own_text()
                    } else {
                        text
                    });
                }
                return Some(value.own_text());
            }
        }
        None
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// Reads the next element, skipping what is not one.
    fn read_one(&mut self) -> Option<Element> {
        self.skip_misc();
        if self.peek() != Some(b'<') || self.starts_with(b"</") {
            return None;
        }
        self.read_element()
    }

    /// Skips what is not an element: whitespace, a declaration, a comment, a
    /// doctype, or stray text.
    fn skip_misc(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.bump();
            }
            if self.starts_with(b"<!--") || self.starts_with(b"<?") || self.starts_with(b"<!") {
                self.skip_past_gt();
                continue;
            }
            // Text between two elements, or a closing tag that closes nothing
            // at this level, is skipped as bytes.
            if self.peek() != Some(b'<') || self.starts_with(b"</") {
                if self.peek().is_none() {
                    return;
                }
                self.bump();
                continue;
            }
            return;
        }
    }

    /// Reads one element, from its opening tag to its closing tag.
    fn read_element(&mut self) -> Option<Element> {
        debug_assert_eq!(self.peek(), Some(b'<'));
        self.bump();

        // The name runs to whitespace, `/` or `>`.
        let start = self.at;
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') {
                break;
            }
            self.bump();
        }
        if self.at == start {
            return None;
        }
        let name = String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned();

        // The rest of the opening tag, which says whether it closes itself.
        let mut tag = String::new();
        loop {
            let byte = self.peek()?;
            self.bump();
            if byte == b'>' {
                break;
            }
            tag.push_str(&String::from_utf8_lossy(&[byte]));
        }
        if tag.trim_end().ends_with('/') {
            return Some(Element {
                name,
                text: String::new(),
                children: Vec::new(),
            });
        }

        let mut text = String::new();
        let mut children = Vec::new();

        loop {
            // A document that ended without closing its root element is not a
            // document.
            self.peek()?;
            if self.starts_with(b"</") {
                self.skip_past_gt();
                return Some(Element {
                    name,
                    text,
                    children,
                });
            }
            if self.starts_with(b"<!--") || self.starts_with(b"<?") || self.starts_with(b"<!") {
                self.skip_past_gt();
                continue;
            }
            if self.peek() == Some(b'<') {
                children.push(self.read_element()?);
                continue;
            }
            let start = self.at;
            while matches!(self.peek(), Some(byte) if byte != b'<') {
                self.bump();
            }
            let run = String::from_utf8_lossy(&self.bytes[start..self.at]);
            text.push_str(&decode(&run));
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn bump(&mut self) {
        self.at += 1;
    }

    /// Skips past the next `>`.
    fn skip_past_gt(&mut self) {
        while let Some(byte) = self.peek() {
            self.bump();
            if byte == b'>' {
                return;
            }
        }
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes[self.at..].starts_with(prefix)
    }
}

/// Undoes what XML escapes.
fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        let entity = &rest[1..end];
        let whole = &rest[..=end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => match entity.strip_prefix('#') {
                Some(digits) => {
                    let code = match digits.strip_prefix('x').or(digits.strip_prefix('X')) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => digits.parse::<u32>().ok(),
                    };
                    match code.and_then(char::from_u32) {
                        Some(c) => out.push(c),
                        // An entity that names no character is left as it
                        // came: dropping it would change the text.
                        None => out.push_str(whole),
                    }
                }
                None => out.push_str(whole),
            },
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Writes the JSON shape this command emits, with Go's trailing newline.
fn write_json<T: Serialize>(value: &T) -> Result<(), Stop> {
    crate::indexcmd::write_json(value).map_err(|err| Stop(format!("{err:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(feed: &str) -> Site {
        Site {
            title: "Vane".to_owned(),
            url: "https://example.com".to_owned(),
            feed: feed.to_owned(),
        }
    }

    #[test]
    fn a_site_with_a_feed_is_pinged_with_its_name_address_and_feed() {
        let call = say(&site("https://example.com/rss.xml"));
        assert!(call.contains("weblogUpdates.extendedPing"));
        // The page that changed is the site itself, then the feed: the address
        // appears twice.
        assert_eq!(
            call.matches("<string>https://example.com</string>").count(),
            2
        );
        assert!(call.contains("<string>https://example.com/rss.xml</string>"));
        // The declaration is one line, and the call is the other: some readers
        // take the text around a value for the value itself.
        assert_eq!(call.lines().count(), 2);
    }

    #[test]
    fn a_site_without_a_feed_is_pinged_plainly() {
        let call = say(&site(""));
        assert!(call.contains("weblogUpdates.ping"));
        assert!(!call.contains("extendedPing"));
        assert_eq!(call.matches("<string>").count(), 2);
    }

    #[test]
    fn what_a_title_holds_is_escaped_not_interpreted() {
        let call = say(&Site {
            title: "A & B <c>".to_owned(),
            url: String::new(),
            feed: String::new(),
        });
        assert!(call.contains("A &amp; B &lt;c&gt;"));
        assert!(!call.contains("<c>"));
    }

    #[test]
    fn an_answer_that_took_the_ping_says_so() {
        let answer = "<?xml version=\"1.0\"?><methodResponse><params><param><value>\
            <struct>\
              <member><name>flerror</name><value><boolean>0</boolean></value></member>\
              <member><name>message</name><value>Thanks for the ping.</value></member>\
            </struct>\
        </value></param></params></methodResponse>";
        assert_eq!(spoken(answer).unwrap(), "Thanks for the ping.");
    }

    #[test]
    fn an_answer_that_refused_is_an_error_with_its_reason() {
        let answer = "<methodResponse><params><param><value><struct>\
            <member><name>flerror</name><value><boolean>1</boolean></value></member>\
            <member><name>message</name><value>Your site is not indexed.</value></member>\
            </struct></value></param></params></methodResponse>";
        assert_eq!(spoken(answer).unwrap_err(), "Your site is not indexed.");
    }

    #[test]
    fn a_fault_is_named_by_its_code_and_string() {
        let answer = "<methodResponse><fault><value><struct>\
            <member><name>faultCode</name><value><int>4</int></value></member>\
            <member><name>faultString</name><value>Too many pings.</value></member>\
            </struct></value></fault></methodResponse>";
        assert_eq!(spoken(answer).unwrap_err(), "fault 4: Too many pings.");
    }

    #[test]
    fn an_answer_that_is_not_xml_is_refused_whole() {
        assert_eq!(
            spoken("<html>404</html>").unwrap_err(),
            "the answer is not an XML-RPC response"
        );
        assert_eq!(
            spoken("").unwrap_err(),
            "the answer is not an XML-RPC response"
        );
    }

    #[test]
    fn a_boolean_one_and_a_message_is_what_refuses_a_ping() {
        // The case `flerror` is there for: a service that answered 200 and
        // still did not take the ping.
        let answer = "<methodResponse><params><param><value><struct>\
            <member><name>flerror</name><value><boolean>1</boolean></value></member>\
            </struct></value></param></params></methodResponse>";
        assert_eq!(spoken(answer).unwrap_err(), "the service reports an error");
    }

    #[test]
    fn entities_are_read_back_as_the_characters_they_stand_for() {
        assert_eq!(decode("a &amp; b"), "a & b");
        assert_eq!(decode("&#65;&#x42;"), "AB");
        assert_eq!(decode("&nope;"), "&nope;");
    }
}
