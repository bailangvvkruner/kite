//! `kite index` and `kite list`: the cache, and what is in it.
//!
//! The index is a cache derived from the markdown files, so both of these are
//! the same two things in different clothes: `index` brings the cache into
//! agreement with the tree and says what the pass did, and `list` reads the tree
//! through the cache after doing the same pass, because a listing of a project
//! nobody has indexed yet would be an empty list over a folder full of posts.
//!
//! What they print is the Go side's words, down to the shapes: an author's
//! scripts read these lines, and a tool that says `12 items` where the other
//! says `12 item(s) in the index` is a tool that broke a script while pretending
//! to be the same program.

use std::collections::BTreeMap;

use clap::Args;
use serde::Serialize;

use crate::project;

/// `kite index`: bring the derived content index up to date.
#[derive(Debug, Args)]
pub struct Index {
    /// discard the index and rebuild it from scratch
    #[arg(long)]
    rebuild: bool,
}

/// `kite list`: list content from the index.
#[derive(Debug, Args)]
pub struct List {
    /// only list this content kind
    #[arg(long)]
    kind: Option<String>,

    /// only list items carrying this tag
    #[arg(long)]
    tag: Option<String>,

    /// maximum number of items
    #[arg(long, default_value_t = 20)]
    limit: usize,

    /// continue from a previous page
    #[arg(long)]
    cursor: Option<String>,
}

/// What one indexing pass did, in the shape `-j` prints it.
#[derive(Debug, Serialize)]
struct Report {
    scanned: usize,
    indexed: usize,
    skipped: usize,
    removed: usize,
    items: i64,
    took: String,
}

pub fn run(cmd: Index, json: bool) -> std::process::ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("kite: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(index(&cmd, json)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kite: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn index(cmd: &Index, json: bool) -> anyhow::Result<()> {
    let root = project::open_root()?;
    let project = project::Project::open(&root)?;
    let writer = kite_index::write::Writer::open(&root).await?;

    // The clock is read here rather than by the writer: what the answer reports
    // is how long the pass took, and the pass is the whole call.
    let started = std::time::Instant::now();
    let (stats, problems) = match cmd.rebuild {
        true => writer.rebuild(&project.kinds).await?,
        false => writer.reconcile(&project.kinds).await?,
    };
    let took = started.elapsed();

    let items = writer
        .index()
        .count("contents")
        .await
        .map_err(|err| anyhow::anyhow!("count the index: {err}"))?;
    // A file the pass refused is a line an author can act on, and a pass that
    // refused files must not look like one that found none.
    for problem in &problems {
        eprintln!("kite: {}: {}", problem.path, problem.reason);
    }

    let report = Report {
        scanned: stats.scanned,
        indexed: stats.indexed,
        skipped: stats.skipped,
        removed: stats.removed,
        items,
        took: rounded(took),
    };
    if json {
        return write_json(&report);
    }
    println!(
        "scanned {}, indexed {}, skipped {}, removed {} ({})",
        report.scanned, report.indexed, report.skipped, report.removed, report.took
    );
    println!("{} item(s) in the index", report.items);
    Ok(())
}

/// How long a pass took, as Go's `Duration.String` writes it.
///
/// The value is rounded to a tenth of a millisecond first -- `time.Duration`
/// rounds its own `String` that way -- so that a report of `(12.3ms)` is a
/// report of the same pass either side. A pass that took less than half of that
/// is `0s`, which is what Go prints for a zero duration, and half of it rounds
/// up to `100µs`, which is what Go's `Round` does with a half.
fn rounded(took: std::time::Duration) -> String {
    // Go's `Round` is half away from zero, and a duration is never negative.
    let tenths = (took.as_nanos() + 50_000) / 100_000;
    if tenths == 0 {
        return "0s".to_owned();
    }
    let whole = tenths / 10;
    let fraction = tenths % 10;
    if whole == 0 {
        return "100µs".to_owned();
    }
    if whole < 1000 {
        if fraction == 0 {
            return format!("{whole}ms");
        }
        return format!("{whole}.{fraction}ms");
    }
    let seconds = whole / 1000;
    let millis = whole % 1000;
    if fraction == 0 && millis == 0 {
        return format!("{seconds}s");
    }
    let millis_text = if fraction == 0 {
        format!("{millis:03}")
    } else {
        format!("{millis:03}.{fraction}")
    };
    format!("{seconds}.{millis_text}s")
}

pub fn run_list(cmd: List, json: bool) -> std::process::ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("kite: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(list(&cmd, json)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kite: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn list(cmd: &List, json: bool) -> anyhow::Result<()> {
    let root = project::open_root()?;
    let project = project::Project::open(&root)?;
    let writer = kite_index::write::Writer::open(&root).await?;
    // The tree is brought up to date first for the same reason a server does it
    // at startup: the listing reads the cache, and the cache is what the files
    // said the last time somebody looked.
    if let Err(err) = writer.reconcile(&project.kinds).await {
        eprintln!("kite: index: {err:#}");
    }

    let mut query = crate::query::Query {
        limit: cmd.limit,
        ..crate::query::Query::default()
    };
    if let Some(kind) = &cmd.kind {
        query.kinds = vec![kind.clone()];
    }
    if let Some(tag) = &cmd.tag {
        let mut terms = BTreeMap::new();
        terms.insert("tag".to_owned(), vec![tag.clone()]);
        query.terms_any = terms;
    }
    // A cursor the client carried back is decoded before anything is asked, so
    // a broken one is a sentence about the cursor rather than an empty page.
    // The reader would decode it too, but it would then say nothing about
    // which parameter was wrong.
    query.cursor = match &cmd.cursor {
        Some(cursor) => Some(
            crate::query::Cursor::decode(cursor)
                .ok_or_else(|| anyhow::anyhow!("content: malformed cursor: {cursor}"))?,
        ),
        None => None,
    };
    query
        .normalize()
        .map_err(|err| anyhow::anyhow!("content: {}", err.0))?;
    // A cursor carries one value per sort key, so one taken from a different
    // ordering cannot continue this one. Go refuses it by name rather than
    // answering a first page that looks like a next one.
    if let Some(cursor) = &query.cursor
        && cursor.values.len() != query.sort.len()
    {
        anyhow::bail!("content: unsupported query: cursor does not match the sort order");
    }

    let index = crate::db::ReadModel::new(root.join(project::INDEX_PATH), false);
    let page = index.list(&query).await?;
    if json {
        return write_page(&page);
    }
    for row in &page.rows {
        // The date is the first column and its absence is still a column: a
        // draft has no publication date, and a listing whose columns shift by
        // whether one is there is a listing nobody can read down.
        let date = match row.published_at {
            Some(unix) => crate::wire::date(unix),
            None => "          ".to_owned(),
        };
        println!("{}  {:<8} {:<9} {}", date, row.kind, row.status, row.title);
    }
    if page.has_more {
        println!();
        println!("more results: --cursor {}", page.next_cursor);
    }
    Ok(())
}

/// One item in the JSON the Go command prints.
///
/// This is not the API's wire shape and must not become it. `kite list -j`
/// encodes `content.Page[content.Summary]` straight, so the keys are the Go
/// field names and every field is present even when it is empty -- a client
/// reading `"Pinned"` and getting nothing back is a client reading a different
/// answer. `Meta` carries values restored the way `metajson.Unmarshal` restores
/// them, because that is what a Go `map[string]any` holds by the time it is
/// encoded.
#[derive(Debug, Serialize)]
struct CliSummary {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Kind")]
    kind: String,
    #[serde(rename = "Slug")]
    slug: String,
    #[serde(rename = "Title")]
    title: String,
    #[serde(rename = "Status")]
    status: String,
    // A Go map with no entries encodes as null rather than `{}`, which is the
    // one place this shape differs from the API's.
    #[serde(rename = "Taxonomies")]
    taxonomies: Option<BTreeMap<String, Vec<String>>>,
    #[serde(rename = "Locale")]
    locale: String,
    #[serde(rename = "Locator")]
    locator: String,
    #[serde(rename = "Revision")]
    revision: String,
    #[serde(rename = "CreatedAt")]
    created_at: String,
    #[serde(rename = "UpdatedAt")]
    updated_at: String,
    #[serde(rename = "PublishedAt")]
    published_at: Option<String>,
    #[serde(rename = "Excerpt")]
    excerpt: String,
    #[serde(rename = "Meta")]
    meta: crate::meta::Value,
    #[serde(rename = "WordCount")]
    word_count: i64,
    #[serde(rename = "CJKCount")]
    cjk_count: i64,
    #[serde(rename = "Images")]
    images: Vec<String>,
    #[serde(rename = "Pinned")]
    pinned: bool,
    #[serde(rename = "ModifiedAt")]
    modified_at: String,
}

/// The page as the Go command prints it, which is `content.Page[T]`.
#[derive(Debug, Serialize)]
struct CliPage {
    #[serde(rename = "Items")]
    items: Vec<CliSummary>,
    #[serde(rename = "NextCursor")]
    next_cursor: String,
    #[serde(rename = "HasMore")]
    has_more: bool,
}

fn write_page(page: &crate::query::Page) -> anyhow::Result<()> {
    let items = page
        .rows
        .iter()
        .map(|row| {
            let terms = page.terms.get(&row.id).filter(|terms| !terms.is_empty());
            cli_summary(row, terms)
        })
        .collect::<Vec<_>>();
    let listed = CliPage {
        items,
        next_cursor: page.next_cursor.clone(),
        has_more: page.has_more,
    };
    write_json(&listed)
}

fn cli_summary(row: &crate::db::Row, terms: Option<&BTreeMap<String, Vec<String>>>) -> CliSummary {
    let meta = crate::meta::of(&row.meta_json);
    let pinned = meta.pins();
    let images: Vec<String> = serde_json::from_str(&row.images_json).unwrap_or_default();
    CliSummary {
        id: row.id.clone(),
        kind: row.kind.clone(),
        slug: row.slug.clone(),
        title: row.title.clone(),
        status: row.status.clone(),
        taxonomies: terms.cloned(),
        locale: row.locale.clone(),
        locator: row.locator.clone(),
        revision: row.revision.clone(),
        created_at: crate::wire::time(row.created_at),
        updated_at: crate::wire::time(row.updated_at),
        published_at: row
            .published_at
            .filter(|unix| *unix != 0)
            .map(crate::wire::time),
        excerpt: row.excerpt.clone(),
        meta,
        word_count: row.word_count,
        cjk_count: row.cjk_count,
        images,
        pinned,
        modified_at: crate::wire::instant_of(row.modified_ns),
    }
}

pub(crate) fn write_json<T: Serialize>(value: &T) -> anyhow::Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    // Go's encoder escapes `&`, `<` and `>` inside a string, and serde_json
    // does not; a URL with two query parameters is written `\u0026amp;` by the
    // Go side and `&` by a plain serde round trip. The escape is applied to
    // the serialised document rather than to its values, because that is the
    // one place where every string is already quoted.
    text = String::from_utf8(crate::wire::go_escape(text.as_bytes()))?;
    // One trailing newline, as Go's `json.Encoder` writes: it ends the document
    // rather than starting a new one, so there is no `println!` here.
    text.push('\n');
    print!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::rounded;

    #[test]
    fn a_duration_is_written_as_go_writes_one() {
        // What Go's `time.Duration.String` says, in the range a pass lives in.
        let cases = [
            (0u64, "0s"),
            (50_000, "100µs"),
            (100_000, "100µs"),
            (1_000_000, "1ms"),
            (12_300_000, "12.3ms"),
            (123_000_000, "123ms"),
            (1_000_000_000, "1s"),
            (1_234_000_000, "1.234s"),
            (12_345_000_000, "12.345s"),
        ];
        for (nanos, want) in cases {
            assert_eq!(
                rounded(std::time::Duration::from_nanos(nanos)),
                want,
                "{nanos} ns"
            );
        }
    }
}
