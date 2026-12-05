//! A `multipart/form-data` body, read the way Go's `mime/multipart` reads one.
//!
//! Only what an upload needs: the first part with a given name, as the bytes
//! between its headers and the boundary that ends it. A browser's upload is the
//! shape this is written against -- CRLF lines, one file under one name -- and
//! anything else is refused as a whole rather than half-read.

use axum::body::Body;
use axum::http::HeaderMap;

/// Why a body did not yield the part that was asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    /// The body is larger than it was allowed to be, envelope and all.
    TooLarge,
    /// Not a multipart body, no boundary, or no part by that name.
    NoPart,
}

/// The bytes of the first part named `name`, or why there are none.
///
/// The whole body is bounded before anything is parsed, the way the Go side
/// bounds it before it parses: an oversized upload is refused rather than held
/// in memory first. `most` is the size the part itself may be; the envelope
/// around it -- headers, boundaries, and the other fields a form carries -- is
/// given room on top of that.
pub async fn part(
    headers: &HeaderMap,
    body: Body,
    name: &str,
    most: usize,
) -> Result<Vec<u8>, Why> {
    /// What a form may add around a file of `most` bytes.
    const ENVELOPE: usize = 64 << 10;

    let bytes = axum::body::to_bytes(body, most + ENVELOPE)
        .await
        .map_err(|_| Why::TooLarge)?;
    let boundary = boundary(headers).ok_or(Why::NoPart)?;
    let found = find(&bytes, boundary.as_bytes(), name).ok_or(Why::NoPart)?;
    // The envelope was given its room above; the picture has none of its own
    // beyond this.
    if found.len() > most {
        return Err(Why::TooLarge);
    }
    Ok(found)
}

/// Every uploaded file part named `name`, returning `(filename, bytes)` pairs.
///
/// The entire request body is bounded by `most` bytes plus multipart envelope
/// overhead before parsing so an oversized batch upload is rejected early.
pub async fn parts(
    headers: &HeaderMap,
    body: Body,
    name: &str,
    most: usize,
) -> Result<Vec<(String, Vec<u8>)>, Why> {
    const ENVELOPE: usize = 256 << 10;

    let bytes = axum::body::to_bytes(body, most + ENVELOPE)
        .await
        .map_err(|_| Why::TooLarge)?;
    let boundary = boundary(headers).ok_or(Why::NoPart)?;
    let found = find_all(&bytes, boundary.as_bytes(), name);
    if found.is_empty() {
        return Err(Why::NoPart);
    }
    let total: usize = found.iter().map(|(_, data)| data.len()).sum();
    if total > most {
        return Err(Why::TooLarge);
    }
    Ok(found)
}

fn find_all(body: &[u8], boundary: &[u8], name: &str) -> Vec<(String, Vec<u8>)> {
    let dash = [b"--".as_slice(), boundary].concat();
    let Some(mut at) = start(body, &dash) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    loop {
        let after = at + dash.len();
        match body.get(after..) {
            Some(rest) if rest.starts_with(b"--") => break,
            Some(rest) if rest.starts_with(b"\r\n") => {}
            _ => break,
        }
        let Some((headers, from)) = headers_at(body, after + 2) else {
            break;
        };
        let Some(to) = end_of(body, from, &dash) else {
            break;
        };
        if let Some((named, filename)) = disposition(&headers)
            && named == name
            && !filename.is_empty()
        {
            out.push((filename.to_owned(), body[from..to].to_vec()));
        }
        at = to + 2;
    }
    out
}

/// The boundary a `Content-Type` declares, when it declares a multipart body.
///
/// The media type is compared without its case and the parameter is looked for
/// by name, because a browser writes both the way it likes and the body is
/// judged by the boundary it was written with.
fn boundary(headers: &HeaderMap) -> Option<String> {
    let kind = headers
        .get(axum::http::header::CONTENT_TYPE)?
        .to_str()
        .ok()?;
    let mut parameters = kind.split(';');
    if !parameters
        .next()?
        .trim()
        .eq_ignore_ascii_case("multipart/form-data")
    {
        return None;
    }
    let mut found = None;
    for parameter in parameters {
        let Some((key, value)) = parameter.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("boundary") {
            continue;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(value);
        if !value.is_empty() {
            found = Some(value.to_owned());
        }
    }
    found
}

/// The bytes of the first part named `name`.
///
/// A body may carry a preamble before the first boundary, which is skipped the
/// way Go skips it; a part is found by walking the boundaries in order, so the
/// cost of a form is the cost of its parts and nothing more.
fn find(body: &[u8], boundary: &[u8], name: &str) -> Option<Vec<u8>> {
    let dash = [b"--".as_slice(), boundary].concat();
    let mut at = start(body, &dash)?;
    loop {
        let after = at + dash.len();
        match body.get(after..) {
            // Two dashes close the body: there is no part by that name in it.
            Some(rest) if rest.starts_with(b"--") => return None,
            Some(rest) if rest.starts_with(b"\r\n") => {}
            _ => return None,
        }
        // The headers of this part, and where its bytes begin.
        let (headers, from) = headers_at(body, after + 2)?;
        let to = end_of(body, from, &dash)?;
        // A part with no file name is a form field, not a file: the Go side
        // keeps those apart too, and asks for the file only.
        if let Some((named, filename)) = disposition(&headers)
            && named == name
            && !filename.is_empty()
        {
            return Some(body[from..to].to_vec());
        }
        // The CRLF before the next boundary is part of the delimiter, so the
        // next part starts two bytes after the end of this one.
        at = to + 2;
    }
}

/// Where the first boundary starts, or nothing when the body has none.
fn start(body: &[u8], dash: &[u8]) -> Option<usize> {
    if body.starts_with(dash) {
        return Some(0);
    }
    // A preamble is allowed, but the boundary after it still has to begin a line.
    let mut needle = b"\r\n".to_vec();
    needle.extend_from_slice(dash);
    window(body, &needle, 0).map(|at| at + 2)
}

/// The offset of `needle` in `body` at or after `from`.
fn window(body: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > body.len() {
        return None;
    }
    body[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

/// The headers of a part, as `(name, value)` pairs with the names lowered, and
/// the offset its bytes begin at.
fn headers_at(body: &[u8], from: usize) -> Option<(Vec<(String, String)>, usize)> {
    let mut headers = Vec::new();
    let mut at = from;
    loop {
        let end = window(body, b"\r\n", at)?;
        if end == at {
            // The empty line that separates the headers from the bytes.
            return Some((headers, end + 2));
        }
        let line = std::str::from_utf8(&body[at..end]).ok()?;
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
        at = end + 2;
    }
}

/// Where a part's bytes end: the CRLF that begins the line of the next boundary.
fn end_of(body: &[u8], from: usize, dash: &[u8]) -> Option<usize> {
    let mut needle = b"\r\n".to_vec();
    needle.extend_from_slice(dash);
    window(body, &needle, from)
}

/// The name and the file name a part was given, from its `Content-Disposition`.
///
/// A part without one is no part: a form that sends a field and no name has
/// sent nothing this can look for.
fn disposition(headers: &[(String, String)]) -> Option<(&str, &str)> {
    let (_, value) = headers
        .iter()
        .find(|(name, _)| name == "content-disposition")?;
    let mut parameters = value.split(';');
    // `form-data` or `attachment`: only a part with a name is a field.
    parameters.next()?;
    let mut name = None;
    let mut filename = None;
    for parameter in parameters {
        let Some((key, value)) = parameter.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(value);
        match key.trim() {
            key if key.eq_ignore_ascii_case("name") => name = Some(value),
            key if key.eq_ignore_ascii_case("filename") => filename = Some(value),
            _ => {}
        }
    }
    Some((name?, filename.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of one part, under the one name a form would give it.
    fn form(boundary: &str, name: &str, data: &[u8]) -> Vec<u8> {
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"a.png\"\r\n\
             Content-Type: image/png\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        body
    }

    #[test]
    fn a_part_is_the_bytes_between_its_headers_and_the_boundary() {
        let body = form("x", "file", b"picture");
        assert_eq!(
            find(&body, b"x", "file").as_deref(),
            Some(b"picture".as_slice())
        );
    }

    #[test]
    fn a_part_nobody_named_is_no_part() {
        let body = form("x", "other", b"picture");
        assert_eq!(find(&body, b"x", "file"), None);
    }

    #[test]
    fn a_field_named_file_is_not_a_file() {
        // A form field called `file` and no file at all: what was uploaded is
        // missing, however the form spelled it.
        let body =
            b"--x\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\na note\r\n--x--\r\n";
        assert_eq!(find(body, b"x", "file"), None);
    }

    #[test]
    fn a_preamble_is_skipped() {
        let mut body = b"written by something\r\n".to_vec();
        body.extend_from_slice(&form("x", "file", b"picture"));
        assert_eq!(
            find(&body, b"x", "file").as_deref(),
            Some(b"picture".as_slice())
        );
    }

    #[test]
    fn a_part_is_found_after_another_one() {
        let mut body =
            b"--x\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\na note\r\n".to_vec();
        body.extend_from_slice(
            b"--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\n\r\n",
        );
        body.extend_from_slice(b"picture\r\n--x--\r\n");
        assert_eq!(
            find(&body, b"x", "file").as_deref(),
            Some(b"picture".as_slice())
        );
    }

    #[test]
    fn a_body_with_no_boundary_has_no_part() {
        assert_eq!(find(b"picture", b"x", "file"), None);
    }

    #[tokio::test]
    async fn a_picture_bigger_than_it_may_be_is_refused_by_the_part_reader() {
        // The envelope gets its own room; the picture has none beyond its own
        // size, however much room the form around it used.
        let body = form("x", "file", b"0123456789");
        let request = axum::http::Request::builder()
            .header("content-type", "multipart/form-data; boundary=x")
            .body(Body::from(body))
            .unwrap();
        let (parts, body) = request.into_parts();
        assert_eq!(
            part(&parts.headers, body, "file", 9).await.unwrap_err(),
            Why::TooLarge
        );
    }
}
