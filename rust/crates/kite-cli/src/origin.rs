//! Where a state-changing request came from.
//!
//! A cookie travels with a request whoever caused it, so a session cannot be
//! what decides a write on its own: a page on another site can make a browser
//! post here with the credentials the browser already holds. This is the other
//! half of the door -- Go's `http.CrossOriginProtection`, which its API asks
//! before it looks at who is asking, because a cross-site request carrying a
//! valid cookie is exactly the case that would pass that check.
//!
//! The standard library's check is four rules in this order (see
//! `net/http/csrf.go`):
//!
//! 1. `GET`, `HEAD` and `OPTIONS` change nothing, so they are always allowed --
//!    which is also why nothing here may be given a safe verb if it writes.
//! 2. `Sec-Fetch-Site` is what every browser has sent since 2023: `same-origin`
//!    and `none` are this site's own requests; anything else -- `cross-site`, and
//!    `same-site` -- is another site's.
//! 3. With neither header there is nothing to compare: `curl` sends neither,
//!    and refusing it would refuse every script. That is the standard library's
//!    reading, not an oversight, and it is written down here because it is the
//!    one rule that fails open.
//! 4. Otherwise `Origin` names the site, and the request is this site's when the
//!    host inside it is the host the request was sent to. An `Origin` that does
//!    not parse is another site's, since nothing here can tell which one it is.
//!
//! The last rule compares two strings, so the side that produced one of them has
//! to produce it the way `net/url` does: that is most of this file. Only the
//! `Host` field of a parsed `Origin` is ever compared, but the userinfo, the path
//! and the fragment are still read, because a URL that fails to parse fails
//! whole -- `http://ex%41mple.com` is not a host this side may read as
//! `example.com`, and neither may it be forgiven for being one.

use axum::http::{HeaderMap, Method};

/// The header a proxy in front of this server uses to say which host the
/// request was addressed to, before it rewrote `Host` to reach this one.
///
/// It matters only when somebody else's proxy stands in front: the Go side sets
/// it when it forwards the API to this implementation. A browser never sends a
/// header under this name, so it cannot be forged by the page the check is here
/// to stop -- and it is read before `Host`, because behind a proxy `Host` is the
/// proxy's own address rather than the caller's.
pub const FORWARDED_HOST: &str = "x-forwarded-host";

/// Whether this request was caused by another site, and so may not be answered.
///
/// `host` is the host the request was addressed to, as bytes: the `Host` header,
/// or what a proxy in front says it was. Bytes rather than text because a `Host`
/// header may hold any, and a host written with `%` escapes may decode to bytes
/// that are not text at all.
pub fn cross_site(method: &Method, headers: &HeaderMap, host: &[u8]) -> bool {
    // A safe method changes nothing, so there is nothing to protect. The list is
    // the standard library's, and it is the reason a route that writes may not
    // be reached by one of them.
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return false;
    }

    // One value rather than all of them, because the check reads one header.
    // No trimming: whatever arrived is what is compared.
    let field = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());

    match field("sec-fetch-site") {
        // What a browser sends for this site's own requests, and for a request
        // it made itself rather than one a page made.
        Some("same-origin") | Some("none") => return false,
        // `cross-site`, and `same-site` with it: another site on the same
        // registrable domain is another site.
        Some(_) => return true,
        // No such header: an older browser, and `Origin` is what is left.
        None => {}
    }

    let Some(origin) = field("origin") else {
        // Neither header is present: the standard library assumes a same-origin
        // or non-browser request and allows it.
        return false;
    };
    if origin.is_empty() {
        return false;
    }

    // The host the origin names, or nothing when the URL does not parse -- which
    // for this question is the same as a different site, because a request whose
    // origin cannot be read cannot be shown to be this one.
    match named_host(origin) {
        Some(named) => named != host,
        None => true,
    }
}

/// The host a request was addressed to, as its headers say.
pub fn address(headers: &HeaderMap) -> &[u8] {
    for name in [FORWARDED_HOST, "host"] {
        if let Some(value) = headers.get(name) {
            let value = value.as_bytes();
            if !value.is_empty() {
                return value;
            }
        }
    }
    b""
}

/// The host an absolute URL names, read the way `net/url` reads it.
pub fn named_host(raw: &str) -> Option<Vec<u8>> {
    // `Parse` cuts the fragment off first, and only then reads the rest, so a
    // control byte in the fragment is not what `parse` refuses. (It is refused
    // by the fragment's own escape check only if it is written as one.)
    let (url, fragment) = match raw.split_once('#') {
        Some((url, fragment)) => (url, Some(fragment)),
        None => (raw, None),
    };
    if url.bytes().any(|byte| byte < b' ' || byte == 0x7f) {
        return None;
    }
    if url == "*" {
        // `Parse` answers a URL whose path is the asterisk, and no host.
        return Some(Vec::new());
    }
    let (scheme, mut rest) = split_scheme(url);
    // The query is cut before anything else is read and is never decoded: a bad
    // escape in a query is a bad escape in a query, which `Parse` accepts.
    if let Some((before, _)) = rest.split_once('?') {
        rest = before;
    }
    if !rest.starts_with('/') {
        if !scheme.is_empty() {
            // `http:example.com` is opaque: a scheme and a path with no host.
            return Some(Vec::new());
        }
        // A relative reference whose first segment holds a colon is refused
        // rather than read as a scheme.
        if rest.split('/').next().unwrap_or_default().contains(':') {
            return None;
        }
    }

    // `//host/path` has an authority; anything else has an empty host and the
    // rest is a path. `///path` is a path on purpose -- `Parse` reads three
    // slashes as one path and not as an empty authority.
    let authority = rest
        .strip_prefix("//")
        .filter(|rest| !(scheme.is_empty() && rest.starts_with('/')));
    let host = match authority {
        Some(authority) => {
            let (authority, path) = match authority.find('/') {
                Some(at) => (&authority[..at], &authority[at..]),
                None => (authority, ""),
            };
            if !escapes_ok(path) {
                return None;
            }
            parse_authority(&scheme, authority)?
        }
        None => {
            if !escapes_ok(rest) {
                return None;
            }
            Vec::new()
        }
    };
    if let Some(fragment) = fragment
        && !escapes_ok(fragment)
    {
        return None;
    }
    Some(host)
}

/// A leading `scheme:` and what follows it, or the whole string as a path.
///
/// The scheme is the one part of a URL that is never escaped, so it is read as
/// letters, digits and three punctuation marks until a colon. Its case is folded,
/// because `Parse` folds it.
fn split_scheme<'a>(raw: &'a str) -> (String, &'a str) {
    for (at, byte) in raw.bytes().enumerate() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' => {}
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                if at == 0 {
                    return (String::new(), raw);
                }
            }
            b':' => {
                if at == 0 {
                    // `Parse` refuses a URL that starts with a colon.
                    return (String::new(), raw);
                }
                return (raw[..at].to_ascii_lowercase(), &raw[at + 1..]);
            }
            // Anything else ends the search: there is no scheme here.
            _ => return (String::new(), raw),
        }
    }
    (String::new(), raw)
}

/// `userinfo@` and then a host and port.
fn parse_authority(scheme: &str, authority: &str) -> Option<Vec<u8>> {
    // The last `@` separates, because a userinfo may hold one.
    let (userinfo, host) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    let host = parse_host(scheme, host)?;
    if let Some(info) = userinfo {
        if !valid_userinfo(info) {
            return None;
        }
        // Read for its escapes and thrown away: only the host is compared, and
        // nothing here ever prints a password.
        let parts = match info.split_once(':') {
            Some((user, password)) => [Some(user), Some(password)],
            None => [Some(info), None],
        };
        for part in parts.into_iter().flatten() {
            if !escapes_ok(part) {
                return None;
            }
        }
    }
    Some(host)
}

/// A host, with the port after it, decoded the way `net/url` decodes one in a
/// host: only bytes that are not ASCII may be escaped, and `%25` may stand for a
/// literal percent.
fn parse_host(scheme: &str, host: &str) -> Option<Vec<u8>> {
    if let Some(open) = host.rfind('[') {
        // `[` opens an IP-literal, and only at the start of a host.
        if open > 0 {
            return None;
        }
        return literal(host);
    }
    if let Some(first) = host.find(':') {
        // A host holds at most one colon and what follows is a port of digits.
        // `http://a:b:80` was read as `a:b` with port `80` before Go 1.26;
        // `urlstrictcolons` is on now, so for http and https the first colon is
        // the port's and the rest is not digits.
        let strict = scheme == "http" || scheme == "https";
        let at = match host.rfind(':') {
            Some(last) if last != first && !strict => last,
            _ => first,
        };
        if !valid_optional_port(&host[at..]) {
            return None;
        }
    }
    unescape(host, Mode::Host).ok()
}

/// A host written in brackets: an IPv6 address, optionally with a zone.
fn literal(host: &str) -> Option<Vec<u8>> {
    let close = host.rfind(']')?;
    let port = &host[close + 1..];
    if !valid_optional_port(port) {
        return None;
    }
    let port = unescape(port, Mode::Host).ok()?;
    let inside = &host[1..close];
    // RFC 6874: `%25` introduces a zone, and a zone follows the rules for zones
    // rather than the ones for hosts -- Windows puts spaces in one.
    let inside = match inside.find("%25") {
        Some(at) => {
            let address = unescape(&inside[..at], Mode::Host).ok()?;
            let zone = unescape(&inside[at..], Mode::Zone).ok()?;
            [address, zone].concat()
        }
        None => unescape(inside, Mode::Host).ok()?,
    };
    // The address itself is text, because an IP-literal is an address and
    // nothing else; a zone that decoded to bytes is left as they are, which is
    // what `net/url` keeps and what a comparison would fail on either way.
    let text = String::from_utf8(inside.clone()).ok()?;
    if !ipv6(&text) {
        return None;
    }
    let mut out = vec![b'['];
    out.extend_from_slice(&inside);
    out.push(b']');
    out.extend_from_slice(&port);
    Some(out)
}

/// Whether text is an IPv6 address, with an optional non-empty zone.
///
/// `netip.ParseAddr` reads an IPv4 address here too, and `net/url` then refuses
/// it as an IP-literal: per RFC 3986 only an IPv6 address may stand in brackets.
/// `Ipv6Addr` answers that question already -- it refuses a bare `1.2.3.4` -- so
/// this asks it once.
fn ipv6(text: &str) -> bool {
    let address = match text.split_once('%') {
        // An empty zone is refused even though the address alone would be fine.
        Some((_, zone)) if zone.is_empty() => return false,
        Some((address, _)) => address,
        None => text,
    };
    address.parse::<std::net::Ipv6Addr>().is_ok()
}

/// A `:` and then digits, or nothing at all.
fn valid_optional_port(port: &str) -> bool {
    match port.strip_prefix(':') {
        Some(digits) => digits.bytes().all(|byte| byte.is_ascii_digit()),
        None => port.is_empty(),
    }
}

/// Whether text may be a userinfo, which is a narrower set of bytes than a
/// password is.
fn valid_userinfo(text: &str) -> bool {
    text.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '-' | '.'
                    | '_'
                    | ':'
                    | '~'
                    | '!'
                    | '$'
                    | '&'
                    | '\''
                    | '('
                    | ')'
                    | '*'
                    | '+'
                    | ','
                    | ';'
                    | '='
                    | '%'
                    // Allowed because `@` is only the delimiter: a userinfo
                    // holding one is read up to the last `@`, not the first.
                    | '@'
            )
    })
}

/// Whether every `%` in text starts an escape of two hexadecimal digits.
///
/// What a path, a query, a fragment and a userinfo are checked for and nothing
/// else: their decoded bytes are never compared, so only the form matters. A
/// `%` that is neither is what `net/url` refuses, and it refuses the whole URL.
fn escapes_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            if at + 2 >= bytes.len() || !is_hex(bytes[at + 1]) || !is_hex(bytes[at + 2]) {
                return false;
            }
            at += 3;
            continue;
        }
        at += 1;
    }
    true
}

/// Which part of a URL a raw byte is being read in.
///
/// `net/url`'s table marks the same bytes safe in both -- what differs is which
/// of them the parse above has already taken as structure, and which escapes
/// are allowed -- so both modes share the set below and only the escape rules
/// tell them apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Host,
    Zone,
}

/// Whether a byte has to be escaped in this part of a URL.
///
/// The set is `net/url`'s own `encoding_table.go`, byte for byte: every printable
/// byte but space, `#`, `%`, `/`, `?`, `@`, `[`-adjacent punctuation it keeps,
/// `\`, `^`, backtick, `{`, `|`, `}`, and the three that a host keeps for its
/// own syntax. A test beside this file checks every byte of it, because a table
/// copied by hand is a table that loses a character.
fn should_escape(byte: u8, _mode: Mode) -> bool {
    const KEPT: &[u8] =
        b"!\"$&'()*+,-.0123456789:;<=>ABCDEFGHIJKLMNOPQRSTUVWXYZ[]_abcdefghijklmnopqrstuvwxyz~";
    !KEPT.contains(&byte)
}

/// Decodes `%` escapes, refusing the ones `net/url` refuses in this part.
///
/// A host may escape only bytes that are not ASCII, `%25` for the zone
/// identifiers RFC 6874 introduced, and nothing below `%08`; a zone may escape
/// what a host may hold unescaped (and a space, which Windows puts in one).
fn unescape(text: &str, mode: Mode) -> Result<Vec<u8>, ()> {
    let bytes = text.as_bytes();
    let mut escapes = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            if bytes[at] < 0x80 && should_escape(bytes[at], mode) {
                return Err(());
            }
            at += 1;
            continue;
        }
        escapes += 1;
        if at + 2 >= bytes.len() || !is_hex(bytes[at + 1]) || !is_hex(bytes[at + 2]) {
            return Err(());
        }
        let value = hex(bytes[at + 1]) << 4 | hex(bytes[at + 2]);
        let written = &bytes[at..at + 3];
        // RFC 3986 allows percent-encoding in a host only for non-ASCII bytes;
        // `%25` is the one exception, for a zone identifier.
        if mode == Mode::Host && value < 0x80 && written != b"%25" {
            return Err(());
        }
        // A zone may be escaped, but not to introduce bytes it could not hold
        // written out -- a space excepted, because Windows puts one in a zone.
        if mode == Mode::Zone
            && written != b"%25"
            && value != b' '
            && should_escape(value, Mode::Host)
        {
            return Err(());
        }
        at += 3;
    }
    if escapes == 0 {
        return Ok(bytes.to_vec());
    }
    let mut out = Vec::with_capacity(bytes.len() - 2 * escapes);
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            out.push(hex(bytes[at + 1]) << 4 | hex(bytes[at + 2]));
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    // A host escaped to bytes that are not text is kept as they are: `net/url`
    // keeps them, and they cannot equal a `Host` header that was text, so both
    // sides refuse in the end and both refuse for the same reason.
    Ok(out)
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

/// The value of one hexadecimal digit, for a byte already known to be one.
fn hex(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn asked(method: &str, headers: &[(&str, &str)], host: &str) -> bool {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        cross_site(
            &Method::from_bytes(method.as_bytes()).unwrap(),
            &map,
            host.as_bytes(),
        )
    }

    #[test]
    fn a_safe_method_is_never_a_cross_site_request() {
        for method in ["GET", "HEAD", "OPTIONS"] {
            assert!(!asked(
                method,
                &[("sec-fetch-site", "cross-site")],
                "example.com"
            ));
            assert!(!asked(
                method,
                &[("origin", "https://evil.example")],
                "example.com"
            ));
        }
        assert!(asked(
            "POST",
            &[("sec-fetch-site", "cross-site")],
            "example.com"
        ));
        assert!(asked(
            "PUT",
            &[("sec-fetch-site", "cross-site")],
            "example.com"
        ));
        assert!(asked(
            "DELETE",
            &[("origin", "https://evil.example")],
            "example.com"
        ));
    }

    #[test]
    fn sec_fetch_site_says_what_origin_would_have_said() {
        assert!(!asked(
            "POST",
            &[("sec-fetch-site", "same-origin")],
            "example.com"
        ));
        assert!(!asked("POST", &[("sec-fetch-site", "none")], "example.com"));
        // Two sites on one registrable domain are two sites.
        assert!(asked(
            "POST",
            &[("sec-fetch-site", "same-site")],
            "example.com"
        ));
        assert!(asked(
            "POST",
            &[("sec-fetch-site", "cross-site")],
            "example.com"
        ));
        // And it is read before `Origin`, so a header that says cross-site is
        // not rescued by an origin that happens to match.
        assert!(asked(
            "POST",
            &[
                ("sec-fetch-site", "cross-site"),
                ("origin", "https://example.com")
            ],
            "example.com"
        ));
        // A value that is not one of these is another site's.
        assert!(asked(
            "POST",
            &[("sec-fetch-site", "Same-Origin")],
            "example.com"
        ));
    }

    #[test]
    fn a_request_with_neither_header_is_allowed() {
        assert!(!asked("POST", &[], "example.com"));
        assert!(!asked("POST", &[("origin", "")], "example.com"));
    }

    #[test]
    fn an_origin_that_names_this_host_is_allowed_and_another_is_not() {
        assert!(!asked(
            "POST",
            &[("origin", "http://example.com")],
            "example.com"
        ));
        assert!(!asked(
            "POST",
            &[("origin", "https://example.com")],
            "example.com"
        ));
        assert!(!asked(
            "POST",
            &[("origin", "http://example.com/")],
            "example.com"
        ));
        assert!(!asked(
            "POST",
            &[("origin", "http://example.com:8080")],
            "example.com:8080"
        ));
        assert!(asked(
            "POST",
            &[("origin", "http://example.com:8080")],
            "example.com"
        ));
        assert!(asked(
            "POST",
            &[("origin", "https://evil.example")],
            "example.com"
        ));
        // The case of the host is not folded: `net/url` keeps what it read.
        assert!(asked(
            "POST",
            &[("origin", "https://EXAMPLE.com")],
            "example.com"
        ));
        assert!(!asked(
            "POST",
            &[("origin", "https://EXAMPLE.com")],
            "EXAMPLE.com"
        ));
        // `null` is what a sandboxed frame sends, and it is nobody's host.
        assert!(asked("POST", &[("origin", "null")], "example.com"));
        assert!(asked("POST", &[("origin", "https://evil.example")], ""));
        assert!(!asked("POST", &[("origin", "http://")], ""));
    }

    #[test]
    fn an_origin_that_does_not_parse_is_another_site() {
        // A percent escape in a host that is an ASCII byte: `net/url` refuses
        // it, so the origin cannot be read as this host.
        assert!(asked(
            "POST",
            &[("origin", "http://ex%41mple.com")],
            "exAmple.com"
        ));
        assert!(asked(
            "POST",
            &[("origin", "http://ex%zzmple.com")],
            "example.com"
        ));
        assert!(asked(
            "POST",
            &[("origin", "http://example.com:80x")],
            "example.com"
        ));
        assert!(asked(
            "POST",
            &[("origin", "http://example.com ")],
            "example.com"
        ));
        // A control byte anywhere before the fragment refuses the URL.
        assert!(asked(
            "POST",
            &[("origin", "http://exa\tmple.com")],
            "example.com"
        ));
        assert!(asked("POST", &[("origin", "http://[::1")], "example.com"));
        assert!(asked(
            "POST",
            &[("origin", "http://[1.2.3.4]")],
            "[1.2.3.4]"
        ));
        assert!(asked("POST", &[("origin", "example.com")], "example.com"));
        assert!(asked(
            "POST",
            &[("origin", "example.com:80")],
            "example.com:80"
        ));
        // A bad escape in the fragment refuses the whole URL, although the
        // fragment is not what is compared.
        assert!(asked(
            "POST",
            &[("origin", "http://example.com#%zz")],
            "example.com"
        ));
        assert!(!asked(
            "POST",
            &[("origin", "http://example.com#%41")],
            "example.com"
        ));
        // A bad escape in the query does not: the query is cut, not decoded.
        assert!(!asked(
            "POST",
            &[("origin", "http://example.com?x=%zz")],
            "example.com"
        ));
    }

    #[test]
    fn an_origin_is_read_the_way_net_url_reads_one() {
        for (origin, host) in [
            ("http://example.com", Some("example.com")),
            ("http://example.com/", Some("example.com")),
            ("http://example.com/a/b?c#d", Some("example.com")),
            ("http://example.com:8080", Some("example.com:8080")),
            ("http://example.com:", Some("example.com:")),
            ("HTTPS://EXAMPLE.com", Some("EXAMPLE.com")),
            ("//example.com", Some("example.com")),
            ("///example.com", Some("")),
            ("http:///path", Some("")),
            ("http://", Some("")),
            ("http:example.com", Some("")),
            ("http:/example.com", Some("")),
            ("*", Some("")),
            ("null", Some("")),
            ("", Some("")),
            ("http://user:pass@example.com", Some("example.com")),
            ("http://user:p@ssword@example.com", Some("example.com")),
            ("http://@example.com", Some("example.com")),
            ("http://ex%C3%A9mple.com", Some("exémple.com")),
            ("http://ex%25ample.com", Some("ex%ample.com")),
            ("http://a b.com", None),
            ("http://a<b.com", Some("a<b.com")),
            ("http://[::1]", Some("[::1]")),
            ("http://[::1]:8080", Some("[::1]:8080")),
            ("http://[::1]:", Some("[::1]:")),
            ("http://[::ffff:1.2.3.4]", Some("[::ffff:1.2.3.4]")),
            ("http://[fe80::1%25en0]", Some("[fe80::1%en0]")),
            ("http://[fe80::1%25a%20b]", Some("[fe80::1%a b]")),
            ("http://[::1][::2]", None),
            ("http://[::1]x", None),
            ("http://a[b]c", None),
            ("http://a:b:80", None),
            ("custom://a:b:80", Some("a:b:80")),
            ("http://a:80:80", None),
            ("http://]", Some("]")),
            ("http://] ", None),
            (
                "http://example.com#raw control \u{1} is in the fragment",
                Some("example.com"),
            ),
        ] {
            let read = named_host(origin).map(|host| String::from_utf8_lossy(&host).into_owned());
            assert_eq!(
                read.as_deref(),
                host,
                "net/url reads {origin:?} as {host:?}"
            );
        }
    }

    #[test]
    fn a_host_that_was_escaped_to_bytes_that_are_not_text_is_kept_as_they_are() {
        // `ex%8ample.com` is `ex` and then 0x8a: `net/url` keeps the byte, and
        // a comparison against a `Host` header -- which is text -- then fails
        // rather than being replaced by something that would match.
        assert_eq!(
            named_host("http://ex%8ample.com").unwrap(),
            vec![
                b'e', b'x', 0x8a, b'm', b'p', b'l', b'e', b'.', b'c', b'o', b'm'
            ]
        );
    }
}
