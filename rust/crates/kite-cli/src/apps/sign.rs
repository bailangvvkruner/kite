//! The signature an index carries, read the way minisign writes it.
//!
//! An index is a plain JSON file on somebody else's server, and the archives it
//! names are plain zips on servers of their own. Two things make that safe to
//! install from: the index is signed with a key this Kite has compiled in, and
//! every archive is checked against the sha256 the index names. So a mirror of
//! Kite's index needs no key of its own — it cannot change what the index says
//! without the private half.
//!
//! Minisign is Ed25519 with two shapes: a signature over the message, and one
//! over *that* signature concatenated with a trusted comment, so that the
//! comment cannot be swapped either. The message itself is signed either as it
//! is (`Ed`) or prehashed with BLAKE2b-512 (`ED`), which is what a signer does
//! for a file too large to hold. Both are accepted; the key id in the signature
//! has to be the one in the key, which is a hint and not a protection.
//!
//! This is the minimum that verifies: there is no signing here, and no
//! reading of a secret key.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use blake2::digest::Digest;
use ed25519_dalek::{Signature, VerifyingKey};

/// The key Kite's own index is signed with. `kite-plus/apps` publishes it as
/// `minisign.pub` and signs `index.json` into `index.json.minisig`.
pub const KEY: &str = "RWS7FFNcKsshXtrnjri11Qk9W6KWQxa1E+bPNr08Bm4vjNbjqyq+FEEt";

/// The two algorithms a signature names: over the message, or over its
/// BLAKE2b-512 digest.
const ED_DSA: u16 = 0x6445;
const HASH_ED_DSA: u16 = 0x4445;

/// A minisign public key: its id, and the Ed25519 key itself.
#[derive(Debug, Clone)]
pub struct PublicKey {
    id: u64,
    key: [u8; 32],
}

impl PublicKey {
    /// Reads a key as a `.pub` file's second line has it, with or without the
    /// untrusted comment above it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let invalid = || format!("{text:?} is not a minisign public key");
        let body = untrusted_comment(text);
        let bytes = decode(body).ok_or_else(invalid)?;
        if bytes.len() != 42 || alg_of(&bytes) != ED_DSA {
            return Err(invalid());
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes[10..42]);
        Ok(Self {
            id: u64::from_le_bytes(bytes[2..10].try_into().expect("eight bytes")),
            key,
        })
    }

    /// The id a signature has to name to be this key's.
    /// The id minisign writes beside a key, kept as it was written: nothing
    /// here checks it, since what a signature has to match is the key itself.
    #[cfg(test)]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Checks that `signature`, as a `.minisig` file holds it, is this key's
    /// signature of `message`.
    pub fn verify(&self, message: &[u8], signature: &str) -> bool {
        let Some(parsed) = Parsed::read(signature) else {
            return false;
        };
        if parsed.id != self.id {
            return false;
        }
        let Ok(key) = VerifyingKey::from_bytes(&self.key) else {
            return false;
        };
        // A signer prehashes when the message is too large to sign whole, and
        // says so in the algorithm; a verification that ignored it would accept
        // a signature of the digest as a signature of the file.
        let message = match parsed.alg {
            ED_DSA => message.to_vec(),
            HASH_ED_DSA => digest512(message).to_vec(),
            _ => return false,
        };
        if !matches(&key, &message, &parsed.signature) {
            return false;
        }
        // And the trusted comment is signed too, over the signature and the
        // comment together, so that a comment cannot be moved to another one.
        let mut global = parsed.signature.to_vec();
        global.extend_from_slice(parsed.trusted.as_bytes());
        matches(&key, &global, &parsed.comment_signature)
    }
}

/// A `.minisig` file, read.
struct Parsed {
    alg: u16,
    id: u64,
    trusted: String,
    signature: [u8; 64],
    comment_signature: [u8; 64],
}

impl Parsed {
    /// Splits the four lines minisign writes, or nothing when they are not
    /// them.
    fn read(text: &str) -> Option<Self> {
        let mut parts = text.splitn(4, '\n');
        let untrusted = parts.next()?.trim_end_matches('\r');
        let encoded = parts.next()?;
        let trusted = parts.next()?.trim_end_matches('\r');
        let encoded_comment = parts.next()?;
        let untrusted = untrusted.strip_prefix("untrusted comment: ")?;
        let trusted = trusted.strip_prefix("trusted comment: ")?;
        // The comment is signed with the signature, but is not part of what the
        // signature covers: it is read to be checked, never to be believed.
        let _ = untrusted;
        let raw = decode(encoded)?;
        if raw.len() != 74 {
            return None;
        }
        let comment_signature = decode(encoded_comment)?;
        if comment_signature.len() != 64 {
            return None;
        }
        let alg = alg_of(&raw);
        if alg != ED_DSA && alg != HASH_ED_DSA {
            return None;
        }
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&raw[10..74]);
        let mut comment = [0u8; 64];
        comment.copy_from_slice(&comment_signature);
        Some(Self {
            alg,
            id: u64::from_le_bytes(raw[2..10].try_into().expect("eight bytes")),
            trusted: trusted.to_owned(),
            signature,
            comment_signature: comment,
        })
    }
}

/// The body of a key file: the line after an untrusted comment, when the first
/// line is one.
fn untrusted_comment(text: &str) -> &str {
    match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("untrusted comment: ") => rest,
        _ => text,
    }
}

/// Decodes base64, ignoring the line breaks a key file may wrap it with.
fn decode(text: &str) -> Option<Vec<u8>> {
    let compact: String = text.chars().filter(|c| *c != '\r' && *c != '\n').collect();
    BASE64.decode(compact).ok()
}

fn alg_of(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn matches(key: &VerifyingKey, message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(signature) = Signature::from_slice(signature) else {
        return false;
    };
    key.verify_strict(message, &signature).is_ok()
}

/// BLAKE2b with an output of 32 bytes, which is how a key's id is computed.
#[cfg(test)]
fn digest256(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&blake2::Blake2b::<blake2::digest::consts::U32>::digest(
        data,
    ));
    out
}

fn digest512(data: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    out.copy_from_slice(&blake2::Blake2b512::digest(data));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    /// A key pair made from a fixed seed, so that the test has the private half
    /// of the key it verifies with: nothing here may ship one.
    fn keys() -> (SigningKey, PublicKey) {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let public = signing.verifying_key().to_bytes();
        let id = u64::from_le_bytes(digest256(&public)[..8].try_into().unwrap());
        let mut raw = [0u8; 42];
        raw[..2].copy_from_slice(&ED_DSA.to_le_bytes());
        raw[2..10].copy_from_slice(&id.to_le_bytes());
        raw[10..].copy_from_slice(&public);
        let text = BASE64.encode(raw);
        (
            signing,
            PublicKey::parse(&text).expect("the key it just wrote reads"),
        )
    }

    /// A signature as minisign would write it, with the algorithm of `alg`.
    fn sign(signing: &SigningKey, message: &[u8], trusted: &str, alg: u16) -> String {
        let message = match alg {
            HASH_ED_DSA => digest512(message).to_vec(),
            _ => message.to_vec(),
        };
        let signature = signing.sign(&message);
        let mut raw = [0u8; 74];
        raw[..2].copy_from_slice(&alg.to_le_bytes());
        raw[2..10].copy_from_slice(&keys().1.id.to_le_bytes());
        raw[10..].copy_from_slice(&signature.to_bytes());
        let mut global = signature.to_bytes().to_vec();
        global.extend_from_slice(trusted.as_bytes());
        let comment = signing.sign(&global);
        format!(
            "untrusted comment: signature from test key\n{}\ntrusted comment: {trusted}\n{}\n",
            BASE64.encode(raw),
            BASE64.encode(comment.to_bytes())
        )
    }

    #[test]
    fn a_signature_over_the_message_verifies() {
        let (signing, public) = keys();
        let sig = sign(&signing, b"an index", "timestamp:1", ED_DSA);
        assert!(public.verify(b"an index", &sig));
        assert!(
            !public.verify(b"another index", &sig),
            "the bytes the signature covers are the bytes that have to match"
        );
    }

    #[test]
    fn a_signature_over_the_prehashed_message_verifies_too() {
        let (signing, public) = keys();
        let sig = sign(&signing, b"an index", "timestamp:2", HASH_ED_DSA);
        assert!(
            public.verify(b"an index", &sig),
            "ED is the digest, not the file"
        );
        assert!(!public.verify(b"an index\n", &sig));
    }

    #[test]
    fn a_comment_that_was_swapped_is_refused() {
        let (signing, public) = keys();
        let sig = sign(&signing, b"an index", "timestamp:3", ED_DSA);
        let swapped = sig.replace(
            "trusted comment: timestamp:3",
            "trusted comment: timestamp:4",
        );
        assert!(
            !public.verify(b"an index", &swapped),
            "the trusted comment is signed with the signature, so it cannot move"
        );
        let untrusted = sig.replace(
            "untrusted comment: signature from test key",
            "untrusted comment: hello",
        );
        assert!(
            public.verify(b"an index", &untrusted),
            "the untrusted comment is not signed, which is what untrusted means"
        );
    }

    #[test]
    fn another_key_does_not_verify() {
        let (signing, _) = keys();
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let public = other.verifying_key().to_bytes();
        let mut raw = [0u8; 42];
        raw[..2].copy_from_slice(&ED_DSA.to_le_bytes());
        raw[2..10].copy_from_slice(&digest256(&public)[..8]);
        raw[10..].copy_from_slice(&public);
        let stranger = PublicKey::parse(&BASE64.encode(raw)).expect("reads");
        let sig = sign(&signing, b"an index", "timestamp:5", ED_DSA);
        assert!(
            !stranger.verify(b"an index", &sig),
            "the id has to be the key's"
        );
    }

    #[test]
    fn a_byte_that_is_not_a_signature_file_is_refused_rather_than_guessed_at() {
        let (_, public) = keys();
        assert!(!public.verify(b"an index", ""));
        assert!(!public.verify(b"an index", "untrusted comment: only three lines\nAAAA"));
        assert!(!public.verify(b"an index", "hello\nAAAA\ntrusted comment: x\nAAAA\n"));
        assert!(!public.verify(
            b"an index",
            "untrusted comment: x\nnot base64\ntrusted comment: y\nAAAA\n"
        ));
    }

    #[test]
    fn a_key_is_read_with_or_without_its_comment() {
        let key = PublicKey::parse(KEY).expect("Kite's own key reads");
        assert_eq!(
            key.id(),
            0x5e21_cb2a_5c53_14bb,
            "an id nobody checks, kept as written"
        );
        let mut text = String::from("untrusted comment: minisign public key: 5E21CB2A5C5314BB\n");
        text.push_str(KEY);
        text.push('\n');
        assert_eq!(PublicKey::parse(&text).expect("reads").id(), key.id());
        assert_eq!(
            PublicKey::parse("RWnotakey").unwrap_err(),
            "\"RWnotakey\" is not a minisign public key"
        );
    }
}
