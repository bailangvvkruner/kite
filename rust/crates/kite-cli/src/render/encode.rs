//! The compression a page is sent with.
//!
//! A browser says which compressions it takes and a page of prose is a third
//! of its size once one of them is applied, so a server that only ever sent
//! bytes as they are on disk would be slow for no reason. The three it may
//! choose are the three Go's server offers, in the order it prefers them: a
//! client that takes all three gets the smallest, and one that takes none is
//! answered as it asked.
//!
//! A file already compressed -- a picture, a font, an archive -- is left
//! alone: applying another layer only makes it larger. And a file small enough
//! that the header of the encoding is most of what it saves is left alone for
//! the same reason.

use std::io::Write;

/// One of the compressions a browser and this server may agree on, named as the
/// `Content-Encoding` that carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    Identity,
    Zstd,
    Brotli,
    Gzip,
}

impl Encoding {
    /// The name it goes by in a header, or nothing for the bytes as they are.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Encoding::Identity => "",
            Encoding::Zstd => "zstd",
            Encoding::Brotli => "br",
            Encoding::Gzip => "gzip",
        }
    }
}

/// The compressions in the order they are preferred.
///
/// Every evergreen browser takes all three; an older one falls in somewhere
/// down the list, and one that asks for none is answered as it came.
const WANTED: [Encoding; 3] = [Encoding::Zstd, Encoding::Brotli, Encoding::Gzip];

/// Picks the first compression the request says it will take.
///
/// The asking is read plainly -- a name in `Accept-Encoding` -- which is what
/// browsers write. A `q`-value that weights one over another is a subtlety no
/// page was ever served wrong for ignoring.
pub(crate) fn negotiate(accept: &str) -> Encoding {
    WANTED
        .into_iter()
        .find(|encoding| holds(accept, encoding.name()))
        .unwrap_or(Encoding::Identity)
}

/// Whether one header value says a word, whatever case it says it in.
///
/// `Accept-Encoding` is not case sensitive, and the names are short enough that
/// comparing them in place is cheaper than making a lowercase copy to compare
/// against -- which is what this did, on every request, for a word that is
/// almost always written the way the table spells it.
fn holds(value: &str, word: &str) -> bool {
    let (value, word) = (value.as_bytes(), word.as_bytes());
    value
        .windows(word.len())
        .any(|window| window.eq_ignore_ascii_case(word))
}

/// The floor beneath which compression costs more than it carries: the header
/// of the encoding and the `Vary` it drags along are most of a page this small.
pub(crate) const WORTH_COMPRESSING: usize = 1024;

/// Says whether a name is an HTML document, which is the one kind of answer a
/// server may edit after it is drawn: a reload script goes into a page, and a
/// page is what these names are.
pub(crate) fn is_document(name: &str) -> bool {
    let Some(at) = name.rfind('.') else {
        return false;
    };
    let ext = &name[at..];
    ext.eq_ignore_ascii_case(".html") || ext.eq_ignore_ascii_case(".htm")
}

/// Says whether a file is one compression is worth carrying.
///
/// What is already compressed -- a picture, a font, a zip -- only gets larger.
pub(crate) fn text_like(name: &str) -> bool {
    let Some(at) = name.rfind('.') else {
        return false;
    };
    let ext = &name[at..];
    // Compared in place, whatever case the name is written in: the copy this
    // used to make was one allocation per request, in the middle of a walk that
    // has none of its own.
    TEXT_LIKE
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

/// The names a compression is worth carrying, all lowercase.
const TEXT_LIKE: [&str; 12] = [
    ".html",
    ".htm",
    ".css",
    ".js",
    ".mjs",
    ".svg",
    ".xml",
    ".json",
    ".txt",
    ".md",
    ".webmanifest",
    ".map",
];

/// Compresses a body the way asked, returning it as it came when the way is
/// none.
///
/// A failed compression is not a failed request: the bytes as they are answer
/// the asking too, only larger.
pub(crate) fn encode(body: &[u8], encoding: Encoding) -> Vec<u8> {
    match encoding {
        // A compression that was not asked for is the bytes themselves. The
        // callers that can avoid asking for it do, so this arm is the answer to
        // a question nobody has to ask.
        Encoding::Identity => body.to_vec(),
        Encoding::Gzip => {
            let mut out = Vec::new();
            let mut writer =
                flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
            match writer
                .write_all(body)
                .and_then(|()| writer.finish().map(|_| ()))
            {
                Ok(()) => out,
                Err(_) => body.to_vec(),
            }
        }
        Encoding::Brotli => {
            let mut out = Vec::new();
            // The level a page of prose and code blocks compresses nearly as
            // small at as the top of the scale, while costing a fraction of the
            // time -- and this runs while a visitor waits.
            let wrote = {
                let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
                writer.write_all(body).and_then(|()| writer.flush())
            };
            match wrote {
                Ok(()) => out,
                Err(_) => body.to_vec(),
            }
        }
        Encoding::Zstd => match zstd::bulk::compress(body, 5) {
            Ok(compressed) => compressed,
            Err(_) => body.to_vec(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a browser that takes only one compression reads as one that takes
    /// it, whatever the ordering of the list says.
    #[test]
    fn the_first_named_compression_is_the_one_used() {
        assert_eq!(negotiate("gzip"), Encoding::Gzip);
        assert_eq!(negotiate("gzip, deflate, br, zstd"), Encoding::Zstd);
        assert_eq!(negotiate("gzip, deflate, br"), Encoding::Brotli);
        assert_eq!(negotiate("gzip, deflate"), Encoding::Gzip);
        assert_eq!(negotiate(""), Encoding::Identity);
        assert_eq!(negotiate("identity"), Encoding::Identity);
    }

    /// The asking is a header, and a header may be written in any case.
    #[test]
    fn a_compression_is_found_whatever_its_case() {
        assert_eq!(negotiate("GZIP"), Encoding::Gzip);
        assert_eq!(negotiate("Brotli"), Encoding::Brotli);
    }

    /// A document is a page, and a page is the one thing a compression is
    /// withheld from when something is about to edit it.
    #[test]
    fn a_document_is_the_html_a_script_goes_into() {
        assert!(is_document("a/b/index.html"));
        assert!(is_document("INDEX.HTML"));
        assert!(is_document("a.htm"));
        assert!(!is_document("style.css"));
        assert!(!is_document("feed.xml"));
        assert!(!is_document("plain"));
    }

    /// A picture is not compressed again, and neither is a file whose name says
    /// nothing about whether it would be.
    #[test]
    fn only_text_is_worth_compressing() {
        assert!(text_like("a/b/style.css"));
        assert!(text_like("robots.txt"));
        assert!(text_like("feed.XML"));
        assert!(!text_like("a/photo.jpg"));
        assert!(!text_like("font.woff2"));
        assert!(!text_like("no-extension"));
    }

    /// Compressing and reading back gives the bytes that went in, whichever
    /// compression carried them.
    #[test]
    fn a_body_survives_the_round_trip() {
        let body = "the quick brown fox jumps over the lazy dog\n"
            .repeat(200)
            .into_bytes();
        for encoding in [Encoding::Zstd, Encoding::Brotli, Encoding::Gzip] {
            let compressed = encode(&body, encoding);
            assert!(
                compressed.len() < body.len(),
                "{} made it larger",
                encoding.name()
            );
            let back = match encoding {
                Encoding::Gzip => {
                    let mut out = Vec::new();
                    flate2::read::GzDecoder::new(&compressed[..])
                        .read_to_end(&mut out)
                        .map(|_| out)
                }
                Encoding::Brotli => {
                    let mut out = Vec::new();
                    brotli::Decompressor::new(&compressed[..], 4096)
                        .read_to_end(&mut out)
                        .map(|_| out)
                }
                _ => zstd::bulk::decompress(&compressed, body.len()),
            }
            .expect("the body reads back");
            assert_eq!(back, body, "{}", encoding.name());
        }
    }

    /// A compression that is not asked for leaves the bytes alone.
    #[test]
    fn nothing_asked_for_is_nothing_done() {
        let body = b"as it came".to_vec();
        assert_eq!(encode(&body, Encoding::Identity), body);
    }

    use std::io::Read as _;
}
