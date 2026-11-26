//! `kite new <kind> <title>`: one item, from the command line.
//!
//! This is the same write the studio's first save makes, with the questions
//! already answered: the identity is minted here, the address is chosen by the
//! same collision rules, and the bytes are the same encoder's. What is left for
//! the command line to decide is what a title written on a terminal means --
//! which kind it belongs to, whether it starts as a draft, and which paths to
//! print.
//!
//! A published item records the moment it was made as its publication time,
//! because a post typed at a terminal is meant to be the newest thing on the
//! site; a draft records no instant at all, and the index keeps it out of the
//! site until its time comes.

use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Args;
use kite_site::codec;
use kite_site::item::Item;
use kite_site::paths;
use kite_site::scan;
use serde::Serialize;

use crate::create::{self, Refusal};
use crate::project;
use crate::settings::write_atomically;

/// `kite new`.
#[derive(Debug, Args)]
pub struct New {
    /// the kind of item to create, such as post or page
    kind: String,

    /// the title it gets, which also names its file
    title: String,

    /// create the item as a draft
    #[arg(long)]
    draft: bool,
}

/// What `--json` reports: the fields of the item a script needs, and the file
/// it landed in.
///
/// The keys and their order are the Go side's: it answers a map, which a JSON
/// encoder writes in key order, so `locator` comes before `slug`.
#[derive(Debug, Serialize)]
struct Report {
    id: String,
    kind: String,
    locator: String,
    slug: String,
    written: Vec<String>,
}

pub fn run(cmd: New, json: bool) -> ExitCode {
    match make(&cmd, json) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kite: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn make(cmd: &New, json: bool) -> anyhow::Result<ExitCode> {
    // As every command that opens a project: the project is the one this
    // directory is inside of, so `kite new` works from `content/posts`.
    let root = crate::project::open_root()?;
    let project = project::Project::open(&root)?;
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == cmd.kind) else {
        // The kinds it does know are named in the order the configuration
        // lists them, which is the order they were registered in.
        let known: Vec<&str> = project
            .kinds
            .iter()
            .map(|kind| kind.kind.as_str())
            .collect();
        anyhow::bail!(
            "unknown content kind {:?} (known kinds: [{}])",
            cmd.kind,
            known.join(" ")
        );
    };

    // Whole seconds: an authored file names a moment, not a clock reading.
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let made = now.as_secs() as i64;
    let mut item = Item {
        path: String::new(),
        locator: String::new(),
        kind: kind.kind.clone(),
        // The identity is minted from milliseconds, as the studio's is, so the
        // two never collide with each other within one second.
        id: create::new_id(now.as_millis() as u64),
        slug: String::new(),
        title: cmd.title.clone(),
        status: if cmd.draft { "draft" } else { "published" }.to_owned(),
        locale: String::new(),
        aliases: Vec::new(),
        taxonomies: Vec::new(),
        meta: Vec::new(),
        created_at: made,
        updated_at: 0,
        published_at: if cmd.draft { None } else { Some(made) },
        published_at_nanos: 0,
        deleted_at: None,
        // A new body is one newline, which the file keeps as a blank line for
        // the first paragraph to land in.
        body: "\n".to_owned(),
        revision: String::new(),
    };

    let (entries, _problems) = scan::scan(&root, &project.kinds);
    let located: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
    let exists = |locator: &str| root.join(locator).exists();
    if let Err(refusal) = create::settle(&located, kind, &mut item, None, &exists) {
        return refusal.raised();
    }

    let source = paths::source_path(kind, &item.locator);
    let data = codec::encode_new(&item, &kind.taxonomies);
    write_atomically(&root, &source, &data)?;

    if json {
        let report = Report {
            id: item.id.clone(),
            kind: item.kind.clone(),
            slug: item.slug.clone(),
            locator: item.locator.clone(),
            written: vec![source],
        };
        // The two spaces and the trailing newline are the Go side's encoder,
        // and the escaping of `&`, `<` and `>` is what keeps a title with an
        // ampersand the same bytes on both sides.
        let text = serde_json::to_string_pretty(&report)?;
        println!(
            "{}",
            text.replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
        );
        return Ok(ExitCode::SUCCESS);
    }
    println!("{source}");
    Ok(ExitCode::SUCCESS)
}

impl Refusal {
    /// What a command line has to say about a name it could not take.
    ///
    /// A slug collision is the one refusal a person can fix by typing it again;
    /// the other means the kind's folder is full of a thousand names of the same
    /// shape, which is a store that says something is wrong with it.
    fn raised(self) -> anyhow::Result<ExitCode> {
        match self {
            Refusal::Slug(message) => anyhow::bail!("{message}"),
            Refusal::NoName(message) => anyhow::bail!("{message}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kite_site::types::{Kind, Layout};

    fn kind() -> Kind {
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned()],
            ..Kind::default()
        }
    }

    fn item(kind: &str) -> Item {
        Item {
            path: String::new(),
            locator: String::new(),
            kind: kind.to_owned(),
            id: String::new(),
            slug: String::new(),
            title: String::new(),
            status: "published".to_owned(),
            locale: String::new(),
            aliases: Vec::new(),
            taxonomies: Vec::new(),
            meta: Vec::new(),
            created_at: 0,
            updated_at: 0,
            published_at: None,
            published_at_nanos: 0,
            deleted_at: None,
            body: String::new(),
            revision: String::new(),
        }
    }

    fn placed(title: &str, taken: &[(&str, &str, &str)]) -> Result<Item, Refusal> {
        let located: Vec<Item> = taken
            .iter()
            .map(|(slug, locator, locale)| Item {
                // A file on disk carries an identity, which is what makes it
                // somebody else's name rather than this write's own.
                id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned(),
                slug: (*slug).to_owned(),
                locator: (*locator).to_owned(),
                locale: (*locale).to_owned(),
                ..item("post")
            })
            .collect();
        let mut item = Item {
            title: title.to_owned(),
            // The command line leaves the slug empty, so that a title is a
            // name rather than a claim on one.
            ..item("post")
        };
        create::settle(&located, &kind(), &mut item, None, &|_| false)?;
        Ok(item)
    }

    // A title is Kite's to name, so a second post with the same title takes
    // the next free number rather than overwriting the first.
    #[test]
    fn a_second_title_of_the_same_name_gets_the_next_number() {
        let item = placed(
            "Same Title",
            &[("same-title", "content/posts/same-title", "")],
        )
        .expect("a second name is free");
        assert_eq!(item.slug, "same-title-2");
        assert_eq!(item.locator, "content/posts/same-title-2");
    }

    // A title with no letters in it is still a file, and the file is named the
    // way every other nameless item is.
    #[test]
    fn a_title_with_no_letters_is_untitled() {
        let item = placed("!!!", &[]).expect("untitled is free");
        assert_eq!(item.slug, "untitled");
    }

    // The slug and the folder are the same word for an item that has no
    // address yet, which is why one collision check answers both.
    #[test]
    fn a_free_title_takes_its_own_name() {
        let item = placed("Hello, World!", &[]).expect("a first name is free");
        assert_eq!(item.slug, "hello-world");
        assert_eq!(item.locator, "content/posts/hello-world");
    }
}
