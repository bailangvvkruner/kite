//! `kite build`: the whole site, written to disk.
//!
//! A build is the same reading of the project a server does, done once for
//! every page instead of once per request. It draws each page the site has, the
//! files a page keeps beside it, the feed and the sitemap, and the theme's own
//! files -- into a directory beside the output, which is swapped into place
//! only once all of it is written. A build that fails therefore leaves the site
//! that was there, rather than half of a new one.
//!
//! The bytes are the point: what this writes is what the Go implementation
//! writes, so that a site can be built by either and deployed the same way.

use std::collections::{BTreeMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Args;
use serde::Serialize;

use crate::render::site::Site;
use crate::render::theme;

/// What a build's output is called while it is being written, and what the
/// output it replaces is moved to. Both are deleted, which is why they are
/// named by Kite rather than by whatever else happens to be beside the site.
const STAGE: &str = ".kite-stage";
const PREVIOUS: &str = ".kite-previous";

/// The directories of a project a build reads, or that Kite keeps its own
/// state in. An output that is one of these, or inside one, would be taken
/// along by the next build or read back as content.
const OWN_DIRS: [&str; 7] = [
    "content", "static", "layouts", "themes", "plugins", ".kite", ".git",
];

/// What a desktop leaves in a folder it shows, which do not make a directory
/// anyone's.
const JUNK: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Where a project records the directories its builds wrote.
const OUTPUTS: &str = ".kite/outputs";

/// The file a build leaves to say which commit it was built from.
const STAMP: &str = "kite-build.json";

#[derive(Debug, Args)]
pub struct Build {
    /// write the site here instead of the configured directory
    #[arg(short = 'o', long = "output")]
    output: Option<String>,

    /// include unpublished content
    #[arg(long)]
    drafts: bool,

    /// build twice and compare, proving the output is reproducible
    #[arg(long)]
    verify: bool,
}

/// What a build did, in the shape both a reader and a deploy are given it.
#[derive(Debug, Default, Serialize)]
pub(crate) struct Report {
    targets: usize,
    rendered: usize,
    skipped: usize,
    extra: usize,
    files: usize,
    output: String,
    took: String,
    #[serde(skip_serializing_if = "is_false")]
    verified: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    diverged: Vec<String>,
    /// When a scheduled post falls due and the site has to be built again to
    /// publish it. The deploy workflow reads it.
    #[serde(skip_serializing_if = "String::is_empty")]
    next_due: String,
    /// What in a site that built would still trip up its readers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

impl Report {
    /// How a server says a rebuild went, in one line.
    ///
    /// The count is the one a build reports, because it is the one that says
    /// whether anything was written at all: a save that changed nothing but a
    /// trailing newline still rebuilds, and a reader who is told the number can
    /// see that for themselves.
    pub(crate) fn line(&self) -> String {
        format!("{} file(s) in {}", self.files, self.took)
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub fn run(cmd: Build, json: bool) -> ExitCode {
    match build(&cmd, json) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kite: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn build(cmd: &Build, json: bool) -> anyhow::Result<ExitCode> {
    // The project is the one this directory is inside of, not the one it is: a
    // build started from `content/posts` renders the same site as one started
    // at the top.
    let root = crate::project::find_root(&std::env::current_dir()?)?;
    // Said before the build starts, not after: the note is about which Kite
    // would deploy this site, which is worth knowing while the build runs.
    pin_notice(&root);
    let written = perform(&root, cmd.output.as_deref().map(Path::new), cmd.drafts)?;
    present(written, cmd.verify, json)
}

/// What one build wrote, and the project it read to write it.
///
/// The site is carried rather than dropped because `--verify` draws it a second
/// time, and because a server that rebuilds in the background has to be told
/// the same two things a reader of the report is: where the site went, and what
/// path it is published under.
pub(crate) struct Written {
    /// The project, read once.
    pub site: Site,
    /// The directory the site was published to, absolute.
    pub out: PathBuf,
    /// The path the site is published under, as in `/blog`; empty at a host's
    /// own root.
    pub prefix: String,
    /// What was written, in the shape both a reader and a deploy are given it.
    pub report: Report,
    /// How the site spells its pages, which is what a request needs in order to
    /// know which one file to look for.
    pub style: crate::url::Style,
    /// When a scheduled page falls due, if one does.
    ///
    /// A site is built once, and a page dated later is not in it. What keeps the
    /// site from being frozen at that moment is this: the build knows when the
    /// next page becomes public, and whoever keeps the site current can wait
    /// until then rather than until somebody happens to save a file.
    pub next_due: Option<i64>,
}

/// Builds the project at `root` and says what it wrote.
///
/// Nothing is printed: this is what a server calls to rebuild a site the author
/// just changed, and a build report per save would be noise in a terminal that
/// is meant to be showing the server. The one-line summary a server does want is
/// on the report.
pub(crate) fn perform(root: &Path, output: Option<&Path>, drafts: bool) -> anyhow::Result<Written> {
    let site = Site::open_for_build(root, drafts)?;
    // A build refuses a project it cannot fully see: publishing a site with
    // half its content missing says nothing about the half that is gone.
    let problems = site.problems();
    if !problems.is_empty() {
        anyhow::bail!("{}", problems.join("\n"));
    }

    let out = match output {
        Some(written) => written.to_path_buf(),
        None => root.join(&site.config().build.output),
    };
    check_out_dir(root, &out, &site)?;

    let started = Instant::now();
    let mut staging = Staging::begin(&out)?;
    let stats = match render(&site, &mut staging) {
        Ok(stats) => stats,
        Err(err) => {
            let _ = staging.discard();
            return Err(err);
        }
    };
    // Read before the staging directory stops being one: what the report
    // counts is the files of the build that wrote them.
    let files = staging.files().len();
    staging.commit()?;
    let report = Report {
        targets: stats.targets,
        rendered: stats.rendered,
        skipped: stats.skipped,
        extra: stats.extra,
        files,
        output: out.to_string_lossy().into_owned(),
        took: duration(started.elapsed().as_nanos()),
        next_due: stats
            .next_due
            .map(|at| {
                crate::render::time::instant(at).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            })
            .unwrap_or_default(),
        warnings: warnings(&site),
        ..Report::default()
    };
    let next_due = stats.next_due;
    // Only a build that wrote its output is remembered as having written it:
    // the record is what lets the next build replace this directory without
    // asking whether it is Kite's to replace.
    let _ = record_output(root, &out);
    let prefix = site.prefix().to_owned();
    let style = site.style();
    Ok(Written {
        site,
        out,
        prefix,
        style,
        next_due,
        report,
    })
}

/// Writes every file of the site, and says what was written.
struct Stats {
    targets: usize,
    rendered: usize,
    skipped: usize,
    extra: usize,
    next_due: Option<i64>,
}

/// Draws the site into `staging`, and reports what it wrote.
fn render(site: &Site, staging: &mut Staging) -> anyhow::Result<Stats> {
    let mut extra = 0;

    // The theme's own files come first, then enabled plugins' static assets
    // under `plugins/<id>/`, then the project's `static/`: a file both have is
    // the project's, which is the one the project meant.
    copy_theme(site, staging)?;
    for id in &site.config().plugins.enabled {
        let assets = site
            .root()
            .join(crate::plugin::DIR)
            .join(id)
            .join(crate::plugin::ASSETS);
        if assets.is_dir() {
            staging.copy_tree(&assets, &format!("{}/{id}", crate::plugin::DIR))?;
        }
    }
    staging.copy_tree(&site.root().join("static"), "")?;

    let planned = site.planned();
    let mut targets = planned.len();
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if planned.len() < 32 || workers <= 1 {
        for page in &planned {
            let html = site.answer(&page.url).html;
            staging.write(&page.output, html.as_bytes())?;
        }
    } else {
        let chunk_size = planned.len().div_ceil(workers);
        let rendered: Vec<(&str, String)> = std::thread::scope(|s| {
            let handles: Vec<_> = planned
                .chunks(chunk_size)
                .map(|chunk| {
                    s.spawn(move || {
                        chunk
                            .iter()
                            .map(|page| (page.output.as_str(), site.answer(&page.url).html))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            let mut out = Vec::with_capacity(planned.len());
            for handle in handles {
                out.extend(handle.join().expect("render worker panicked"));
            }
            out
        });
        for (output, html) in rendered {
            staging.write(output, html.as_bytes())?;
        }
    }
    // A host serves the site's own page for whatever the site does not have.
    if site.draws_404() {
        staging.write("404.html", site.drawn_404().as_bytes())?;
        targets += 1;
    }

    // A page bundle publishes what it keeps beside it, over whatever else is
    // at the same address: the picture belongs to the page it sits beside.
    for (out, source) in media(site)? {
        let path = site
            .root()
            .join(source.replace('/', std::path::MAIN_SEPARATOR_STR));
        match std::fs::read(&path) {
            Ok(data) => {
                staging.write(&out, &data)?;
                extra += 1;
            }
            // A file that was there when the site was read and is gone now is
            // one the build cannot publish; saying so is better than a page
            // whose picture quietly 404s.
            Err(err) => anyhow::bail!("build: read {}: {err}", source),
        }
    }

    // The feed, the sitemap, WASM `build_complete` outputs, and the stamp:
    // written after the pages and over any static file of the same name.
    for (out, body) in site.extras() {
        staging.write(out, body)?;
        extra += 1;
    }
    for (out, body) in site
        .run_build_complete()
        .map_err(|err| anyhow::anyhow!("{err}"))?
    {
        staging.write(&out, &body)?;
        extra += 1;
    }
    // The stamp is the site's own statement about which commit is live, so a
    // site that says it publishes none does not get one.
    if site.config().build.stamp
        && let Some(commit) = commit(site.root())
    {
        staging.write(STAMP, format!("{{\"commit\":\"{commit}\"}}\n").as_bytes())?;
        extra += 1;
    }

    Ok(Stats {
        targets,
        // v1 never skips: making that decision real later is a change to one
        // condition, not to the shape of a build.
        rendered: targets,
        skipped: 0,
        extra,
        next_due: site.next_due(),
    })
}

/// Copies the theme's own files: the ones it ships as they are.
///
/// The built-in theme keeps its stylesheet in a template, so it has no files
/// of its own to publish. A theme from disk brings its `static/` at the site's
/// root and its `assets/` under `assets/`.
fn copy_theme(site: &Site, staging: &mut Staging) -> anyhow::Result<()> {
    let name = &site.config().theme.name;
    if name.is_empty() || name == theme::BUILTIN {
        return Ok(());
    }
    let dir = site.root().join(theme::DIR).join(name);
    staging.copy_tree(&dir.join("static"), "")?;
    staging.copy_tree(&dir.join("assets"), "assets")?;
    Ok(())
}

/// What each page bundle publishes, by the output path it lands at.
///
/// Under the extension url style every bundle in a section shares one output
/// directory, so two items can own a file of the same name. Publishing one
/// over the other would leave a page showing another page's picture, with
/// nothing said, so the second one stops the build instead.
fn media(site: &Site) -> anyhow::Result<BTreeMap<String, String>> {
    let mut pages: Vec<&crate::render::site::Page> = site.pages().iter().collect();
    // The plan's order, which is the order a build walks its targets in.
    pages.sort_by(|left, right| left.output.cmp(&right.output));

    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    for page in pages {
        let dir = page.item.locator.as_str();
        let files = kite_site::bundle::files(site.root(), dir)
            .map_err(|err| anyhow::anyhow!("build: read {dir}: {err}"))?;
        let parent = match page.output.rfind('/') {
            Some(at) => &page.output[..at],
            None => "",
        };
        for file in files {
            let target = match parent.is_empty() {
                true => file.name.clone(),
                false => format!("{parent}/{}", file.name),
            };
            if let Some(held) = owner.get(&target)
                && held != dir
            {
                anyhow::bail!(
                    "build: {held} and {dir} both own {}; rename one, or use the directory url style",
                    file.name
                );
            }
            owner.insert(target.clone(), dir.to_owned());
            out.insert(
                target,
                match dir.is_empty() {
                    true => file.name,
                    false => format!("{dir}/{}", file.name),
                },
            );
        }
    }
    Ok(out)
}

/// Reports a build, and runs it again when `--verify` asked for proof that it
/// is reproducible.
fn present(mut written: Written, verify: bool, json: bool) -> anyhow::Result<ExitCode> {
    if verify {
        let (diverged, scratch) = verify_build(&written.site, &written.out)?;
        written.report.verified = true;
        written.report.diverged = diverged;
        let _ = std::fs::remove_dir_all(scratch);
    }
    let report = &written.report;

    if json {
        // Go's encoder writes two spaces a level and escapes the three
        // characters an HTML document could be written into, which is what
        // makes its output and this one the same bytes. Those characters
        // cannot appear in JSON outside a string, so the escaping is safe to
        // do to the whole document.
        let text = serde_json::to_string_pretty(report)?;
        println!(
            "{}",
            text.replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
        );
    } else {
        print_build(report);
        for warning in &report.warnings {
            eprintln!("warning: {warning}");
        }
    }

    match report.diverged.is_empty() {
        true => Ok(ExitCode::SUCCESS),
        false => anyhow::bail!(
            "build is not reproducible: {} file(s) differ between two runs",
            report.diverged.len()
        ),
    }
}

/// Renders the site a second time into a scratch directory and compares every
/// byte.
///
/// Reproducibility is not a nicety here: a deploy that cannot rebuild what it
/// deployed cannot be trusted to deploy again, and a difference between two
/// builds of one project is a hidden input somewhere.
fn verify_build(site: &Site, out: &Path) -> anyhow::Result<(Vec<String>, PathBuf)> {
    let scratch = scratch_dir();
    let again = scratch.join("public");
    let mut staging = Staging::begin(&again)?;
    match render(site, &mut staging) {
        Ok(_) => staging.commit()?,
        Err(err) => {
            let _ = staging.discard();
            return Err(err);
        }
    }
    let first = tree(out)?;
    let other = tree(&again)?;
    let mut diverged: Vec<String> = Vec::new();
    for (path, bytes) in &first {
        match other.get(path) {
            Some(theirs) if theirs == bytes => {}
            _ => diverged.push(path.clone()),
        }
    }
    for path in other.keys() {
        if !first.contains_key(path) {
            diverged.push(path.clone());
        }
    }
    diverged.sort();
    diverged.dedup();
    Ok((diverged, scratch))
}

/// Every file under a directory, by its slash separated path within it.
fn tree(root: &Path) -> anyhow::Result<BTreeMap<String, Vec<u8>>> {
    fn walk(at: &Path, under: &str, out: &mut BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(at)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let rel = match under.is_empty() {
                true => name,
                false => format!("{under}/{name}"),
            };
            if path.is_dir() {
                walk(&path, &rel, out)?;
            } else {
                out.insert(rel, std::fs::read(&path)?);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out)?;
    Ok(out)
}

/// A directory of this build's own, for the second run of `--verify`.
fn scratch_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!("kite-verify-{}-{stamp}", std::process::id()));
    let _ = std::fs::create_dir_all(&path);
    path
}

/// What about a site would trip up its readers once it is built.
fn warnings(site: &Site) -> Vec<String> {
    let config = site.config();
    let mut lists: Vec<&str> = Vec::new();
    if config.build.feed {
        lists.push("the feed");
    }
    if config.build.sitemap {
        lists.push("the sitemap");
    }
    if !config.site.base_url.is_empty() || lists.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "site.baseURL is empty, so the links in {} are relative, which feed readers \
         and search engines may not follow; set it in {} or with KITE_SITE_BASEURL",
        lists.join(" and "),
        kite_site::config::NAME
    )]
}

fn print_build(report: &Report) {
    println!(
        "{} target(s), {} rendered, {} extra file(s) ({})",
        report.targets, report.rendered, report.extra, report.took
    );
    println!("{} file(s) written to {}", report.files, report.output);
    if !report.next_due.is_empty() {
        println!(
            "next scheduled post is due {}; build again then to publish it",
            report.next_due
        );
    }
    if !report.verified {
        return;
    }
    if report.diverged.is_empty() {
        println!("\nverified: two builds produced byte-identical output");
        return;
    }
    println!(
        "\nNOT reproducible, {} file(s) differ:",
        report.diverged.len()
    );
    for name in &report.diverged {
        println!("  {name}");
    }
}

/// A go duration, as `Duration.Round(100us).String()` writes one.
///
/// The shape is Go's, not Rust's: a reader compares builds by this line and
/// `kite build --verify` prints it, so `1.2ms`, `300µs` and `1m2.3s` are what a
/// report says.
fn duration(nanos: u128) -> String {
    const US: u128 = 1_000;
    const MS: u128 = 1_000_000;
    const SECOND: u128 = 1_000_000_000;

    // Rounded to a tenth of a millisecond before it is written, which is why
    // the last digit of a build time is never noise.
    let rounded = (nanos + 50_000) / 100_000 * 100_000;
    if rounded == 0 {
        return "0s".to_owned();
    }
    if rounded < SECOND {
        let (prec, unit) = match rounded {
            n if n < US => (0, "ns"),
            n if n < MS => (3, "µs"),
            _ => (6, "ms"),
        };
        let (whole, frac) = split(rounded, prec);
        return format!("{whole}{frac}{unit}");
    }
    let seconds = rounded / SECOND;
    let frac = decimals(rounded % SECOND, 9);
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let mut out = String::new();
    if hours > 0 {
        out.push_str(&format!("{hours}h{}m", minutes % 60));
    } else if minutes > 0 {
        out.push_str(&format!("{minutes}m"));
    }
    out.push_str(&format!("{}{frac}s", seconds % 60));
    out
}

/// A value split into its whole part at `prec` decimal places, as Go's
/// `fmtFrac` writes one: the digits, with the trailing zeros dropped and the
/// point left out when none are left.
fn split(value: u128, prec: u32) -> (u128, String) {
    let scale = 10u128.pow(prec);
    (value / scale, decimals(value % scale, prec))
}

fn decimals(rest: u128, prec: u32) -> String {
    if rest == 0 {
        return String::new();
    }
    let text = format!("{rest:0width$}", width = prec as usize);
    let trimmed = text.trim_end_matches('0');
    format!(".{trimmed}")
}

/// A directory a build writes into and then publishes from.
struct Staging {
    out: PathBuf,
    stage: PathBuf,
    written: Vec<String>,
    created_dirs: HashSet<PathBuf>,
}

impl Staging {
    fn begin(out: &Path) -> anyhow::Result<Self> {
        let out = absolute(out)?;
        let stage = suffixed(&out, STAGE);
        // Whatever is at the staging name is a build's leavings, and it is
        // cleared rather than merged into: a file from a build that failed
        // would otherwise be published by the one that succeeds.
        match std::fs::remove_dir_all(&stage) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => anyhow::bail!("build: clear staging directory: {err}"),
        }
        std::fs::create_dir_all(&stage)
            .map_err(|err| anyhow::anyhow!("build: create staging directory: {err}"))?;
        let mut created_dirs = HashSet::new();
        created_dirs.insert(stage.clone());
        Ok(Staging {
            out,
            stage,
            written: Vec::new(),
            created_dirs,
        })
    }

    /// Stores one output file. The path is site relative and slash separated.
    ///
    /// A path that would leave the output is refused rather than clamped:
    /// rewriting it would put the file where nothing meant it to go, and no
    /// target of a build ever asks for one.
    fn write(&mut self, rel: &str, data: &[u8]) -> anyhow::Result<()> {
        let clean = match output_path(rel) {
            Ok(clean) => clean,
            Err(said) => anyhow::bail!("{said}"),
        };
        let target = self
            .stage
            .join(clean.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent()
            && !self.created_dirs.contains(parent)
        {
            std::fs::create_dir_all(parent)?;
            self.created_dirs.insert(parent.to_path_buf());
        }
        std::fs::File::create(&target)
            .and_then(|mut file| file.write_all(data))
            .map_err(|err| anyhow::anyhow!("build: write {clean}: {err}"))?;
        self.written.push(clean);
        Ok(())
    }

    /// Copies a directory of files that are published as they are.
    ///
    /// A directory that is not there publishes nothing, which is how a project
    /// without a `static/` builds.
    fn copy_tree(&mut self, from: &Path, under: &str) -> anyhow::Result<()> {
        let mut entries: Vec<PathBuf> = match std::fs::read_dir(from) {
            Ok(entries) => entries
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .collect(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => anyhow::bail!("build: read {}: {err}", from.display()),
        };
        // The same order the Go side walks a directory in, so that two builds
        // write the files in the same order and a conflict is found the same
        // way.
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let rel = match under.is_empty() {
                true => name.clone(),
                false => format!("{under}/{name}"),
            };
            if path.is_dir() {
                self.copy_tree(&path, &rel)?;
                continue;
            }
            // A hidden file is not published; a hidden folder still is, which
            // is the one place this differs from what one would guess.
            if name.starts_with('.') {
                continue;
            }
            let data = std::fs::read(&path)
                .map_err(|err| anyhow::anyhow!("build: read {}: {err}", path.display()))?;
            self.write(&rel, &data)?;
        }
        Ok(())
    }

    /// Every path written, in the order it was written.
    fn files(&self) -> &[String] {
        &self.written
    }

    /// Swaps the staged output into place.
    ///
    /// The output is moved aside rather than deleted first, so that the window
    /// in which no site exists at all is as short as a rename.
    fn commit(self) -> anyhow::Result<()> {
        let previous = suffixed(&self.out, PREVIOUS);
        match std::fs::remove_dir_all(&previous) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        if self.out.exists() {
            std::fs::rename(&self.out, &previous)
                .map_err(|err| anyhow::anyhow!("build: move previous output aside: {err}"))?;
        }
        if let Err(err) = std::fs::rename(&self.stage, &self.out) {
            // Put the previous output back rather than leaving nothing behind.
            let _ = std::fs::rename(&previous, &self.out);
            anyhow::bail!("build: publish output: {err}");
        }
        let _ = std::fs::remove_dir_all(&previous);
        Ok(())
    }

    fn discard(self) -> anyhow::Result<()> {
        std::fs::remove_dir_all(&self.stage)?;
        Ok(())
    }
}

/// The site relative path of an output, or a refusal for one that would leave
/// the output directory.
fn output_path(rel: &str) -> Result<String, String> {
    let clean = clean(rel);
    if clean == "." || clean.starts_with('/') || clean == ".." || clean.starts_with("../") {
        return Err(format!(
            "build: refusing to write outside the output directory: {rel:?}"
        ));
    }
    Ok(clean)
}

/// A slash separated path with its `.` and `..` segments resolved, as Go's
/// `path.Clean` resolves one.
fn clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(last) if *last != ".." => {
                    parts.pop();
                }
                // Above the root of a rooted path is the root itself; above a
                // relative one is another `..`.
                _ => match rooted {
                    true => {}
                    false => parts.push(".."),
                },
            },
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

/// An absolute path, as a build names its output.
fn absolute(path: &Path) -> anyhow::Result<PathBuf> {
    Ok(std::path::absolute(path)?)
}

/// A path with a suffix on its name, which is how the staging and previous
/// outputs sit beside the one they belong to.
fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Tells an author when the release their project pins is not the one
/// running.
///
/// A site that pins a release builds and deploys with that release, so a
/// preview made by another Kite is a preview of a different program. The note
/// names both, and both ways to run the one the site actually uses; a pin this
/// binary cannot read, or a build from source that names no release, says
/// nothing at all.
fn pin_notice(root: &Path) {
    let Some(running) = crate::release::names_release(kite_core::VERSION) else {
        return;
    };
    let Ok(file) = crate::lock::read(root) else {
        return;
    };
    let Some(pin) = file.kite else {
        return;
    };
    if pin.version == running {
        return;
    }
    eprintln!(
        "note: {} pins Kite {}, which the deploy builds with, and this is {running};\nrun 'kite wrapper' to build with {running}, or ./kitew to run {}",
        crate::lock::NAME,
        pin.version,
        pin.version
    );
}

/// Refuses an output a build would do damage with.
///
/// A build replaces its output whole, so an output that is the project, holds
/// it, or is inside something the project reads would take the project along
/// with it. And an output Kite did not write is not Kite's to replace: a
/// directory named by mistake, such as a home folder, would lose everything in
/// it.
fn check_out_dir(root: &Path, out: &Path, site: &Site) -> anyhow::Result<()> {
    let out = absolute(out)?;
    let root = absolute(root)?;
    if out.is_file() {
        anyhow::bail!("build: output {} is a file, not a directory", out.display());
    }
    if within(&root, &out) {
        anyhow::bail!("build: output {} would replace the project", out.display());
    }

    // The theme may be linked in from where it is written, such as its own
    // repository outside the project, which is why it is kept by name too.
    let mut keep: Vec<String> = OWN_DIRS.iter().map(|dir| (*dir).to_owned()).collect();
    let name = &site.config().theme.name;
    if !name.is_empty() && name != theme::BUILTIN {
        keep.push(format!("{}/{}", theme::DIR, name));
    }
    for rel in &keep {
        let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if within(&path, &out) {
            anyhow::bail!(
                "build: output {} would replace the project's {rel}",
                out.display()
            );
        }
    }
    for rel in &OWN_DIRS {
        let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if within(&out, &path) {
            anyhow::bail!(
                "build: output {} is inside the project's {rel}; the site needs a directory of its own",
                out.display()
            );
        }
    }
    check_owned(&root, &out, site)
}

/// Refuses an output that holds files Kite did not write.
fn check_owned(root: &Path, out: &Path, site: &Site) -> anyhow::Result<()> {
    let entries = match std::fs::read_dir(out) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    let mut anything = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !JUNK.contains(&name.as_str()) {
            anything = true;
            break;
        }
    }
    if !anything {
        return Ok(());
    }
    // Kite's own is one a build of this project wrote, or, for one built
    // before builds were recorded, one holding the feed or the sitemap this
    // site's own files name.
    if wrote_before(root, out)
        || names_site(out, "sitemap.xml", "<urlset", "<loc>", site)
        || names_site(out, "rss.xml", "<rss", "<link>", site)
    {
        return Ok(());
    }
    anyhow::bail!(
        "build: output {} holds files Kite did not write, and a build replaces its output whole; \
         empty it or choose another directory",
        out.display()
    )
}

/// Whether a build of this project recorded `dir` as its output.
fn wrote_before(root: &Path, dir: &Path) -> bool {
    let Ok(text) =
        std::fs::read_to_string(root.join(OUTPUTS.replace('/', std::path::MAIN_SEPARATOR_STR)))
    else {
        return false;
    };
    text.lines().any(|line| same_dir(line.trim(), dir))
}

/// Whether `dir` holds the XML file of the kind `root` names that gives an
/// address of this site in an element `tag` opens.
fn names_site(dir: &Path, name: &str, root: &str, tag: &str, site: &Site) -> bool {
    let Ok(file) = std::fs::File::open(dir.join(name)) else {
        return false;
    };
    use std::io::Read as _;
    let mut head = vec![0u8; 64 << 10];
    let mut file = file;
    let read = file.read(&mut head).unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..read]);
    // The first address is near the top.
    head.contains(root) && head.contains(&format!("{tag}{}/", site.config().site.base_url))
}

/// Adds `dir` to the project's record of the outputs its builds wrote, leaving
/// out those that are gone, such as an export's.
fn record_output(root: &Path, dir: &Path) -> std::io::Result<()> {
    let out = std::path::absolute(dir)?;
    let record = root.join(OUTPUTS.replace('/', std::path::MAIN_SEPARATOR_STR));
    let mut kept: Vec<String> = vec![out.to_string_lossy().into_owned()];
    if let Ok(text) = std::fs::read_to_string(&record) {
        for line in text.lines() {
            let path = line.trim();
            if path.is_empty() {
                continue;
            }
            let held = Path::new(path);
            if same_dir(path, &out) || !held.is_dir() {
                continue;
            }
            kept.push(path.to_owned());
        }
    }
    kept.sort();
    if let Some(parent) = record.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_whole(&record, format!("{}\n", kept.join("\n")).as_bytes())
}

/// Whether two paths name one directory.
fn same_dir(one: &str, other: &Path) -> bool {
    if one.is_empty() {
        return false;
    }
    let held = Path::new(one);
    if held == other {
        return true;
    }
    match (std::fs::canonicalize(held), std::fs::canonicalize(other)) {
        (Ok(theirs), Ok(ours)) => theirs == ours,
        _ => false,
    }
}

/// Whether one path is the other, or lies inside it.
///
/// The names are compared, and then the directories themselves: through a
/// symlink, or spelled in another case on a disk that ignores case, a path
/// still leads to the same directory.
fn within(path: &Path, dir: &Path) -> bool {
    let mut at = Some(path);
    while let Some(current) = at {
        if current == dir {
            return true;
        }
        if let (Ok(theirs), Ok(ours)) = (std::fs::canonicalize(current), std::fs::canonicalize(dir))
            && theirs == ours
        {
            return true;
        }
        at = current.parent();
    }
    false
}

/// Writes a file whole or not at all.
fn write_whole(name: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = match name.parent() {
        Some(dir) => dir,
        None => Path::new("."),
    };
    let tmp = dir.join(format!(
        ".{}-{}",
        name.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id()
    ));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(data)?;
    }
    match std::fs::rename(&tmp, name) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            Err(err)
        }
    }
}

/// The commit a site is being built from: the one its host names in the
/// environment, or else the HEAD of the repository it is in.
///
/// A site that is not in git has no commit to name, and gets no stamp: a file
/// saying nothing is worse than no file, because the studio reads it back to
/// tell whether a push has reached readers.
fn commit(root: &Path) -> Option<String> {
    // In the order a host's word is trusted: GitHub Actions, Vercel, Cloudflare
    // Pages, Netlify and GitLab CI.
    const VARS: [&str; 5] = [
        "GITHUB_SHA",
        "VERCEL_GIT_COMMIT_SHA",
        "CF_PAGES_COMMIT_SHA",
        "COMMIT_REF",
        "CI_COMMIT_SHA",
    ];
    for name in VARS {
        if let Ok(text) = std::env::var(name) {
            let sha = text.trim().to_ascii_lowercase();
            if is_commit(&sha) {
                return Some(sha);
            }
        }
    }
    let sha = kite_index::git::head(root)?.to_ascii_lowercase();
    is_commit(&sha).then_some(sha)
}

/// Whether a string is a full commit id, sha1 or sha256.
fn is_commit(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_cleaned_the_way_go_cleans_one() {
        for (written, want) in [
            ("", "."),
            (".", "."),
            ("a", "a"),
            ("a/", "a"),
            ("/a", "/a"),
            ("a//b", "a/b"),
            ("a/./b", "a/b"),
            ("a/../b", "b"),
            ("../a", "../a"),
            ("/../a", "/a"),
            ("../../a", "../../a"),
        ] {
            assert_eq!(clean(written), want, "{written:?}");
        }
    }

    #[test]
    fn a_reference_out_of_the_output_is_refused() {
        assert_eq!(output_path("a/b.html").unwrap(), "a/b.html");
        for refused in ["", ".", "..", "../a", "/a"] {
            assert!(output_path(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn a_duration_is_written_the_way_go_writes_one() {
        for (nanos, want) in [
            (0, "0s"),
            // Rounded to a tenth of a millisecond before it is written, so a
            // time under half of one is no time at all.
            (999, "0s"),
            (50_000, "100µs"),
            (149_999, "100µs"),
            (450_000, "500µs"),
            (1_200_000, "1.2ms"),
            (1_234_567, "1.2ms"),
            (12_345_678, "12.3ms"),
            (1_000_000_000, "1s"),
            (1_500_000_000, "1.5s"),
            (62_300_000_000, "1m2.3s"),
            (3_605_000_000_000, "1h0m5s"),
        ] {
            assert_eq!(duration(nanos), want, "{nanos}");
        }
    }

    #[test]
    fn a_commit_is_forty_or_sixty_four_hex_digits() {
        assert!(is_commit("0123456789abcdef0123456789abcdef01234567"));
        assert!(is_commit(&"a".repeat(64)));
        assert!(!is_commit("0123456789abcdef"));
        assert!(!is_commit(&"g".repeat(40)));
    }
}
