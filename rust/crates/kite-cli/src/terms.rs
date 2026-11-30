//! One term, and the two changes to it.
//!
//! A term is a string on the items that carry it rather than a record of its
//! own (see D3), so renaming or removing one rewrites every item carrying it.
//! The client first reads the term, which lists those items and carries an ETag
//! fingerprinting them; the change sends that ETag back, and is refused if any
//! of the items changed, or an item gained or lost the term, since.
//!
//! Terms with one slug are one term, as they share one page on the site:
//! reading, renaming or removing `Go` reaches the items that write `go` as
//! well, and a rename writes the new name on all of them. Renaming a term to
//! its own name is how the ways it is written become one.
//!
//! Two sources, and which one answers is the difference between reading and
//! writing. A read is over the read model, like every other read: the term list
//! is drawn from the index, so the page that opens a term has to be too. The
//! answer to a change is built from the files the change just wrote, because a
//! server that does not own the index (the Go side is the one indexing, under
//! `--impl=rust`) cannot read back what it has not reconciled yet -- and even
//! one that does own it would have to wait for its watcher.

use std::collections::BTreeMap;
use std::fs;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kite_site::codec;
use kite_site::item::{self, Item};
use kite_site::paths;
use kite_site::scan;
use kite_site::term;
use sha2::{Digest, Sha256};

use crate::api;
use crate::contents::{State, internal};
use crate::create;
use crate::db::Row;
use crate::project::Project;
use crate::query::{Cursor, Page, Query};
use crate::settings::write_atomically;
use crate::update::{require_if_match, tag};
use crate::wire;

/// `GET /api/v1/taxonomies/{taxonomy}/terms/{term}`.
pub async fn get(state: &State, taxonomy: &str, term: &str) -> Response {
    let project = state.project().await;
    if !declared(&project, taxonomy) {
        return no_such_taxonomy(taxonomy);
    }
    let carriers = match carriers(state, taxonomy, term).await {
        Ok(carriers) => carriers,
        Err(err) => return internal(err),
    };
    let items = carriers
        .items
        .iter()
        .map(|(row, terms)| Carrier {
            summary: wire::summary_of(row, terms, &project.resolver),
            trashed: carriers.trashed.contains_key(&row.id),
            id: row.id.clone(),
            revision: row.revision.clone(),
            written: terms.get(taxonomy).cloned().unwrap_or_default(),
        })
        .collect::<Vec<_>>();
    answer(&items, taxonomy, term, &project)
}

/// `PUT /api/v1/taxonomies/{taxonomy}/terms/{term}`: a term renamed on every
/// item that carries it, merging it into another term when the new name is
/// already in use.
pub async fn rename(
    state: &State,
    headers: &HeaderMap,
    taxonomy: &str,
    term: &str,
    body: Body,
) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let project = state.project().await;
    if !declared(&project, taxonomy) {
        return no_such_taxonomy(taxonomy);
    }
    let revision = match require_if_match(headers) {
        Ok(revision) => revision,
        Err(refusal) => return *refusal,
    };
    let asked = match api::read::<TermRename>(body).await {
        Ok(asked) => asked,
        Err(refusal) => return *refusal,
    };

    // The name is trimmed first, because a term with a space around it is the
    // same term, and every check below is about the word rather than the
    // whitespace somebody left beside it.
    let name = asked.name.trim().to_owned();
    if name.is_empty() {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name",
            "a term needs a name",
        );
    }
    if name.chars().any(char::is_control) {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name",
            "a term name cannot hold line breaks or other control characters",
        );
    }
    if term::slug(&name).is_empty() {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name",
            "a term name needs more than spaces, slashes and dashes",
        );
    }

    if let Err(refusal) = change(state, &project, taxonomy, term, &name, &revision).await {
        return refusal.response();
    }

    // The answer is the term at its new name, read from the files the change has
    // just written rather than from the index: a server that does not own the
    // index would otherwise describe the project as it was before itself, and
    // the revision it hands out has to be the one the files now have.
    let items = match written_carriers(&project, taxonomy, &name) {
        Ok(items) => items,
        Err(err) => return internal(err),
    };
    answer(&items, taxonomy, &name, &project)
}

/// `DELETE /api/v1/taxonomies/{taxonomy}/terms/{term}`: a term taken off every
/// item that carries it. The items themselves stay.
pub async fn remove(state: &State, headers: &HeaderMap, taxonomy: &str, term: &str) -> Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let project = state.project().await;
    if !declared(&project, taxonomy) {
        return no_such_taxonomy(taxonomy);
    }
    let revision = match require_if_match(headers) {
        Ok(revision) => revision,
        Err(refusal) => return *refusal,
    };
    if let Err(refusal) = change(state, &project, taxonomy, term, "", &revision).await {
        return refusal.response();
    }
    StatusCode::NO_CONTENT.into_response()
}

/// A taxonomy the site declares, which is the question every route here asks
/// before it looks at a term.
fn declared(project: &Project, taxonomy: &str) -> bool {
    kite_site::types::taxonomy_names(&project.kinds)
        .iter()
        .any(|name| name == taxonomy)
}

fn no_such_taxonomy(taxonomy: &str) -> Response {
    api::fail(
        StatusCode::NOT_FOUND,
        "not_found",
        &format!("no such taxonomy: {taxonomy}"),
    )
}

/// The refusal every write here starts with, said the same way by each of them.
fn read_only(state: &State) -> Option<Response> {
    (!state.writable).then(|| {
        api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        )
    })
}

/// One item that carries a term, and the ways its file writes the term.
struct Carrier {
    summary: wire::Summary,
    trashed: bool,
    id: String,
    revision: String,
    /// The terms this item's file holds in the term's taxonomy, in file order.
    written: Vec<String>,
}

/// The carriers of a term as the read model holds them, and which of them are
/// in the trash.
struct Carriers {
    items: Vec<(Row, BTreeMap<String, Vec<String>>)>,
    trashed: BTreeMap<String, ()>,
}

impl Carriers {
    /// The items as the answer's shape, for the fingerprint the ETag carries.
    fn carriers(&self, taxonomy: &str) -> Vec<Carrier> {
        self.items
            .iter()
            .map(|(row, terms)| Carrier {
                summary: wire::Summary::default(),
                trashed: self.trashed.contains_key(&row.id),
                id: row.id.clone(),
                revision: row.revision.clone(),
                written: terms.get(taxonomy).cloned().unwrap_or_default(),
            })
            .collect()
    }
}

/// Every item that carries a term, trashed ones included, and which of them are
/// trashed.
///
/// Two queries rather than one with a flag: the first is the set a change
/// touches, and the second is only which of those are in the trash, so the
/// second is a lookup rather than a second listing.
async fn carriers(state: &State, taxonomy: &str, term: &str) -> anyhow::Result<Carriers> {
    let mut with_trash = asking(taxonomy, term);
    with_trash.include_deleted = true;
    let items = every_item(state, with_trash).await?;

    let mut only_trash = asking(taxonomy, term);
    only_trash.deleted_only = true;
    let deleted = every_item(state, only_trash).await?;
    let trashed = deleted.into_iter().map(|(row, _)| (row.id, ())).collect();
    Ok(Carriers { items, trashed })
}

/// A query for one term of one taxonomy, matched by slug however the items
/// write it.
fn asking(taxonomy: &str, term: &str) -> Query {
    let mut terms_all = BTreeMap::new();
    terms_all.insert(taxonomy.to_owned(), vec![term.to_owned()]);
    Query {
        terms_all,
        ..Query::default()
    }
}

/// Walks a query to its end rather than stopping at one page, which is what a
/// change needs: a term with more carriers than one page holds has to reach
/// every one of them.
async fn every_item(
    state: &State,
    mut query: Query,
) -> anyhow::Result<Vec<(Row, BTreeMap<String, Vec<String>>)>> {
    query
        .normalize()
        .map_err(|refused| anyhow::anyhow!(refused.0))?;
    // The largest page the reader will produce, so that a term held by more
    // items than that costs the fewest round trips.
    query.limit = 500;
    let mut out = Vec::new();
    loop {
        let Page {
            rows,
            terms,
            next_cursor,
            has_more,
        } = state.index.list(&query).await?;
        for row in rows {
            let written = terms.get(&row.id).cloned().unwrap_or_default();
            out.push((row, written));
        }
        if !has_more {
            return Ok(out);
        }
        match Cursor::decode(&next_cursor) {
            Some(cursor) => query.cursor = Some(cursor),
            // A cursor this side cannot read ends the walk rather than failing:
            // the page said there was more, and there is no way to ask for it.
            None => return Ok(out),
        }
    }
}

/// The items carrying a term as the project's files now stand, in the ordering a
/// listing gives them: newest first, the identity breaking ties.
///
/// This is what a change answers with. It is the same item set a read of the
/// term would answer, projected from the file instead of from a row: the excerpt
/// is the one the indexer computes, the modified time is the file's own, and the
/// revision is the digest of the bytes.
fn written_carriers(project: &Project, taxonomy: &str, term: &str) -> anyhow::Result<Vec<Carrier>> {
    let slug = term::slug(term);
    let (entries, problems) = scan::scan(&project.root, &project.kinds);
    if let Some(problem) = problems.first() {
        // A file that will not parse is not the term's fault, but a change says
        // what it is about to answer with, so a short list would be an answer
        // about a project that is not this one.
        return Err(anyhow::anyhow!(
            "file store: read {}: {}",
            problem.path,
            problem.reason
        ));
    }

    let mut out = Vec::new();
    for entry in entries {
        let item = entry.item;
        let written = item
            .taxonomies
            .iter()
            .find(|(name, _)| name == taxonomy)
            .map(|(_, terms)| terms.clone())
            .unwrap_or_default();
        if !written.iter().any(|written| term::slug(written) == slug) {
            continue;
        }
        let Some(kind) = project.kinds.iter().find(|kind| kind.kind == item.kind) else {
            return Err(anyhow::anyhow!(
                "file store: unknown content kind {:?}",
                item.kind
            ));
        };
        let source = paths::source_path(kind, &item.locator);
        let modified_ns = fs::metadata(project.root.join(&source))
            .and_then(|stat| stat.modified())
            .ok()
            .and_then(|at| {
                at.duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|since| since.as_nanos() as i64)
            })
            .unwrap_or_default();
        out.push(Carrier {
            summary: wire::summary_of_file(&item, modified_ns, &project.resolver),
            trashed: item.deleted_at.is_some(),
            id: item.id,
            revision: item.revision,
            written,
        });
    }

    // Newest first, and the identity breaks ties -- which it always does, since
    // two items cannot share one. An item without a publication date sorts as
    // the oldest, as it does in a listing.
    out.sort_by(|a, b| {
        let left = a.summary.published_at.as_deref().unwrap_or("");
        let right = b.summary.published_at.as_deref().unwrap_or("");
        right.cmp(left).then_with(|| b.id.cmp(&a.id))
    });
    Ok(out)
}

/// The answer to a term: its name, how many live items carry it, the page it
/// addresses, the other ways it is written, and every item carrying it.
fn answer(items: &[Carrier], taxonomy: &str, term: &str, project: &Project) -> Response {
    if items.is_empty() {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("no item carries the term: {term}"),
        );
    }

    let names = spellings(items, term);
    let name = names.first().cloned().unwrap_or_default();
    let detail = wire::TermDetail {
        url: project
            .resolver
            .for_term(taxonomy, &name, &project.config.site.language),
        term: name,
        // The items outside the trash, as the term list counts them.
        count: items.iter().filter(|item| !item.trashed).count() as i64,
        variants: names.into_iter().skip(1).collect(),
        items: items
            .iter()
            .map(|item| wire::TermItem {
                summary: item.summary.clone(),
                trashed: item.trashed,
            })
            .collect(),
    };

    let etag = match tag(&revision(items)) {
        Ok(etag) => etag,
        Err(err) => return internal(err.into()),
    };
    match api::succeed(&detail) {
        Ok(mut response) => {
            // The revision travels as an entity tag so a change can send it
            // straight back in If-Match. It fingerprints the set rather than one
            // item: the change reaches every item carrying the term.
            response.headers_mut().insert(header::ETAG, etag);
            response
        }
        Err(err) => internal(err.into()),
    }
}

/// The ways a term's items write it, its name first, as the term list gives
/// them: over the items outside the trash, or all of them when every one is
/// trashed.
fn spellings(items: &[Carrier], term: &str) -> Vec<String> {
    let slug = term::slug(term);
    let counting = |live_only: bool| {
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for item in items {
            if item.trashed && live_only {
                continue;
            }
            for written in &item.written {
                if term::slug(written) == slug {
                    *counts.entry(written.clone()).or_default() += 1;
                }
            }
        }
        counts
    };
    match counting(true) {
        live if !live.is_empty() => term::spellings(&live),
        _ => term::spellings(&counting(false)),
    }
}

/// Fingerprints a term by the items carrying it and their revisions, so an edit
/// to any of them, or an item gaining or losing the term, changes it.
fn revision(items: &[Carrier]) -> String {
    let mut lines = items
        .iter()
        .map(|item| format!("{} {}", item.id, item.revision))
        .collect::<Vec<_>>();
    lines.sort();
    let digest = Sha256::digest(lines.join("\n").as_bytes());
    let mut out = String::from("term:");
    for byte in digest.iter().take(16) {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Why a change could not be made, in the status its own words name.
enum Refusal {
    /// The set of carriers is no longer the one that was read. The revision the
    /// files stand at travels with it, because the Go side answers a stale read
    /// with the current entity tag: the client can retry against it instead of
    /// reading the term a second time to find out what it is.
    Stale(String),
    /// One of the items changed between the check and the write, so the store
    /// refused rather than overwriting. Nothing was written.
    Changed,
    /// No item carries the term, or one the change named is not on disk.
    Missing(String),
    /// The rename asks for the name the term already has, which is not a change.
    AlreadyNamed,
    /// The store refused the content itself, such as an item of a kind that
    /// does not declare the taxonomy.
    Invalid(String),
    /// A failure whose detail is not the caller's business.
    Internal(anyhow::Error),
}

impl Refusal {
    fn response(self) -> Response {
        match self {
            Refusal::Stale(current) => {
                let mut refusal = stale();
                // The tag goes on before the body is written, the way a
                // response's headers do: a client acting on the answer has the
                // current version in hand without a second read.
                if let Ok(etag) = tag(&current) {
                    refusal.headers_mut().insert(header::ETAG, etag);
                }
                refusal
            }
            Refusal::Changed => stale(),
            Refusal::Missing(said) => api::fail(StatusCode::NOT_FOUND, "not_found", &said),
            Refusal::AlreadyNamed => api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "name",
                "the term already has this name",
            ),
            Refusal::Invalid(said) => api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said),
            Refusal::Internal(err) => internal(err),
        }
    }
}

/// The one sentence both a stale read and a write that lost a race is refused
/// with.
fn stale() -> Response {
    api::fail(
        StatusCode::CONFLICT,
        "conflict",
        "the items carrying this term changed since it was read",
    )
}

/// One item a change touches: its identity, and the version the client was
/// shown.
struct Op {
    id: String,
    revision: String,
}

/// Renames a term to `to`, or removes it when `to` is empty, on every item that
/// carries it, provided they are still the items the client was shown.
async fn change(
    state: &State,
    project: &Project,
    taxonomy: &str,
    term: &str,
    to: &str,
    revision: &str,
) -> Result<(), Refusal> {
    let carriers = carriers(state, taxonomy, term)
        .await
        .map_err(Refusal::Internal)?;
    if carriers.items.is_empty() {
        return Err(Refusal::Missing(format!(
            "no item carries the term: {term}"
        )));
    }
    // A stale read is refused before anything is written, so the client can read
    // the term again and decide: the files it was shown are not the ones a
    // change would rewrite. The current revision goes back with the refusal, so
    // that "read it again" is one request rather than two.
    let current = self::revision(&carriers.carriers(taxonomy));
    if current != revision {
        return Err(Refusal::Stale(current));
    }

    // An item that already writes the term as the new name and in no other way
    // is left as it is, and a rename that would change no item is refused rather
    // than written as a no-op.
    let mut ops = Vec::new();
    for (row, terms) in &carriers.items {
        let written = terms.get(taxonomy).cloned().unwrap_or_default();
        if !to.is_empty() && writes_only(&written, term, to) {
            continue;
        }
        ops.push(Op {
            id: row.id.clone(),
            revision: row.revision.clone(),
        });
    }
    if ops.is_empty() {
        return Err(Refusal::AlreadyNamed);
    }

    apply(project, taxonomy, term, to, &ops)
}

/// Whether a list writes a term as `name` and in no other way, which renaming
/// the term to `name` would leave as it is.
fn writes_only(terms: &[String], term: &str, name: &str) -> bool {
    let slug = term::slug(term);
    if term::slug(name) != slug {
        return false;
    }
    terms
        .iter()
        .all(|written| term::slug(written) != slug || written == name)
}

/// Writes the change on every item it names.
///
/// Every revision is compared with the file on disk before the first one is
/// written, so a set that would conflict halfway through leaves every file as it
/// was rather than half renamed. That is what the Go store's `precheck` does for
/// a change set of any length; here there is one kind of change set, and this is
/// its version of it.
fn apply(
    project: &Project,
    taxonomy: &str,
    term: &str,
    to: &str,
    ops: &[Op],
) -> Result<(), Refusal> {
    let (entries, problems) = scan::scan(&project.root, &project.kinds);
    if let Some(problem) = problems.first() {
        return Err(Refusal::Internal(anyhow::anyhow!(
            "file store: read {}: {}",
            problem.path,
            problem.reason
        )));
    }
    let located: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();

    let mut planned = Vec::with_capacity(ops.len());
    for op in ops {
        let Some(existing) = located.iter().find(|item| item.id == op.id) else {
            return Err(Refusal::Missing(format!("content: not found: {}", op.id)));
        };
        let Some(kind) = project.kinds.iter().find(|kind| kind.kind == existing.kind) else {
            return Err(Refusal::Internal(anyhow::anyhow!(
                "file store: unknown content kind {:?}",
                existing.kind
            )));
        };
        if !kind.taxonomies.iter().any(|name| name == taxonomy) {
            return Err(Refusal::Invalid(format!(
                "content: invalid: {} items have no taxonomy {:?}",
                existing.kind, taxonomy
            )));
        }
        let source = paths::source_path(kind, &existing.locator);
        let current = fs::read(project.root.join(&source)).map_err(|err| {
            Refusal::Internal(anyhow::anyhow!("file store: read {source}: {err}"))
        })?;
        // The file is checked against the revision the index named, which is
        // what the ETag the client sent back was drawn from: a file edited
        // between the read and the write is exactly the case the tag exists for.
        if item::revision(&current) != op.revision {
            return Err(Refusal::Changed);
        }
        planned.push((source, current));
    }

    // The moment is read once for the whole change, so that every file it touches
    // says the same thing about when it happened.
    let now = (create::now_millis() / 1000) as i64;
    for (source, current) in planned {
        let data = codec::change_term(&current, taxonomy, term, to, now)
            .map_err(|reason| Refusal::Internal(anyhow::anyhow!("{source}: {reason}")))?;
        if let Err(err) = write_atomically(&project.root, &source, &data) {
            return Err(Refusal::Internal(anyhow::anyhow!(
                "file store: write {source}: {err}"
            )));
        }
    }
    Ok(())
}

/// The request that renames a term.
///
/// Read by a decoder of its own rather than derived, because the words a client
/// is told when its body is wrong are Go's words: both implementations answer the
/// same API, and a client that reads the sentence would otherwise be told
/// something different by each of them.
#[derive(Debug)]
struct TermRename {
    name: String,
}

impl<'de> serde::Deserialize<'de> for TermRename {
    fn deserialize<D>(deserializer: D) -> Result<TermRename, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(Shape)
    }
}

/// The one reader of a rename's JSON, in the order the keys were written.
struct Shape;

impl<'de> serde::de::Visitor<'de> for Shape {
    type Value = TermRename;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a rename")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<TermRename, E> {
        Ok(TermRename {
            name: String::new(),
        })
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<TermRename, A::Error> {
        use serde::de::Error as _;

        let mut name = String::new();
        while let Some(key) = map.next_key::<String>()? {
            // The value is read before it is judged, as Go reads it: a fault
            // inside one key is reported as that key's, not as the next one's.
            let value = map.next_value::<serde_json::Value>()?;
            match key.as_str() {
                "name" => match value {
                    serde_json::Value::Null => name = String::new(),
                    serde_json::Value::String(text) => name = text,
                    other => {
                        return Err(A::Error::custom(format!(
                            "json: cannot unmarshal {} into Go struct field TermRename.name of type string",
                            crate::wire::json_kind(&other)
                        )));
                    }
                },
                // Go refuses a field it does not know rather than ignoring it.
                other => return Err(A::Error::custom(format!("json: unknown field {other:?}"))),
            }
        }
        Ok(TermRename { name })
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<TermRename, E> {
        Err(not_a_rename("bool"))
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<TermRename, E> {
        Err(not_a_rename("number"))
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<TermRename, E> {
        Err(not_a_rename("number"))
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<TermRename, E> {
        Err(not_a_rename("number"))
    }

    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<TermRename, E> {
        Err(not_a_rename("string"))
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<TermRename, A::Error> {
        // Read to the end so that the message is about the array's kind rather
        // than about where in it the reader gave up.
        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Err(not_a_rename("array"))
    }
}

/// What Go says about a value that is not a rename at all.
fn not_a_rename<E: serde::de::Error>(kind: &str) -> E {
    E::custom(format!(
        "json: cannot unmarshal {kind} into Go value of type api.TermRename"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carrier(id: &str, revision: &str, written: &[&str], trashed: bool) -> Carrier {
        Carrier {
            summary: wire::Summary::default(),
            trashed,
            id: id.to_owned(),
            revision: revision.to_owned(),
            written: written.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    // The fingerprint is over the items and their revisions, sorted, so that two
    // answers of the same set agree however the reader happened to page them.
    #[test]
    fn a_terms_revision_fingerprints_its_carriers() {
        let one = revision(&[
            carrier("01J8KQ2P3R4S5T6V7W8X9YZ000", "sha256:a", &["Go"], false),
            carrier("01J8KQ2P3R4S5T6V7W8X9YZ001", "sha256:b", &["go"], true),
        ]);
        let other = revision(&[
            carrier("01J8KQ2P3R4S5T6V7W8X9YZ001", "sha256:b", &["go"], true),
            carrier("01J8KQ2P3R4S5T6V7W8X9YZ000", "sha256:a", &["Go"], false),
        ]);
        assert_eq!(one, other);
        assert!(one.starts_with("term:"), "{one}");
        // Sixteen bytes, as the Go side's `termRevision` keeps: an entity tag is
        // compared, not read, and 128 bits is what a fingerprint of a set needs.
        assert_eq!(one.len(), "term:".len() + 32);
    }

    // A change to any one item, or a set that gained or lost one, is a different
    // term version -- which is the whole reason a rename can be refused.
    #[test]
    fn a_different_set_is_a_different_revision() {
        let one = revision(&[carrier("a", "sha256:a", &["Go"], false)]);
        let edited = revision(&[carrier("a", "sha256:c", &["Go"], false)]);
        let joined = revision(&[
            carrier("a", "sha256:a", &["Go"], false),
            carrier("b", "sha256:b", &["go"], false),
        ]);
        assert_ne!(one, edited);
        assert_ne!(one, joined);
    }

    // The name is the way most live items write the term, and a term held only by
    // trashed items is named by those -- a page that fell back to the requested
    // spelling would rename a tag by asking about it.
    #[test]
    fn a_terms_name_comes_from_its_live_items() {
        let items = [
            carrier("a", "sha256:a", &["go", "Notes"], false),
            carrier("b", "sha256:b", &["Go"], false),
            carrier("c", "sha256:c", &["GO"], true),
        ];
        assert_eq!(spellings(&items, "Go"), vec!["Go", "go"]);
        let only_trash = [
            carrier("c", "sha256:c", &["GO"], true),
            carrier("d", "sha256:d", &["go"], true),
        ];
        // Both used once, so byte order decides, and `GO` sorts before `go`.
        assert_eq!(spellings(&only_trash, "Go"), vec!["GO", "go"]);
    }

    // Renaming a term to the name it is already written as is not a change for
    // that item, which is what makes the whole rename a refusal rather than a
    // rewrite of every file.
    #[test]
    fn an_item_that_already_writes_the_name_is_left_alone() {
        assert!(writes_only(&["Go".to_owned()], "Go", "Go"));
        assert!(writes_only(&["Go".to_owned()], "go", "Go"));
        assert!(!writes_only(
            &["Go".to_owned(), "go".to_owned()],
            "Go",
            "Go"
        ));
        // And a name with another slug is never already written.
        assert!(!writes_only(&["Go".to_owned()], "Go", "Golang"));
    }

    fn rename_of(body: &str) -> Result<TermRename, String> {
        serde_json::from_str::<TermRename>(body).map_err(|err| crate::draft::without_position(&err))
    }

    #[test]
    fn a_rename_is_read_the_way_go_reads_one() {
        assert_eq!(rename_of(r#"{"name":"Journal"}"#).unwrap().name, "Journal");
        // `null` is Go's zero value, which is a rename that names nothing -- and
        // the route refuses that on its own terms rather than here.
        assert_eq!(rename_of("null").unwrap().name, "");
        assert_eq!(rename_of(r#"{"name":null}"#).unwrap().name, "");
        // An unknown field is refused by name, as Go refuses it.
        assert_eq!(
            rename_of(r#"{"name":"a","href":"b"}"#).unwrap_err(),
            r#"json: unknown field "href""#
        );
        assert_eq!(
            rename_of(r#"{"name":5}"#).unwrap_err(),
            "json: cannot unmarshal number into Go struct field TermRename.name of type string"
        );
        assert_eq!(
            rename_of("[]").unwrap_err(),
            "json: cannot unmarshal array into Go value of type api.TermRename"
        );
        assert_eq!(
            rename_of(r#""a""#).unwrap_err(),
            "json: cannot unmarshal string into Go value of type api.TermRename"
        );
    }
}
