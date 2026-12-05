//! Importing content into a Kite project:
//!
//! * CLI `kite import hexo <hexo-site> [dir]` — ports Go's
//!   `internal/importer/hexo`, bringing posts, drafts, pages, bundle assets,
//!   static files and old permalinks (as `aliases`) into a Kite project without
//!   modifying the Hexo source tree.
//! * API `POST /api/v1/import?kind=post` — accepts uploaded `.md` / `.markdown`
//!   files or `.zip` archives (with bundle images / Hexo asset folders) from
//!   the browser studio, writes valid Kite Markdown with fresh ULIDs and
//!   immediately refreshes the SQLite read model.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use clap::Subcommand;
use kite_site::codec;
use kite_site::item::Item;
use kite_site::paths;
use kite_site::scan;
use kite_site::types::{Kind, Layout};
use serde::Serialize;

use crate::api;
use crate::archive;
use crate::contents::{State, internal};
use crate::create::{new_id, now_millis};
use crate::init;
use crate::multipart;
use crate::settings::write_atomically;

/// Maximum total size of an uploaded batch or archive (128 MiB).
const MAX_IMPORT_BYTES: usize = 128 << 20;
const MAX_ZIP_UNPACKED: u64 = 128 << 20;
const MAX_ZIP_FILES: usize = 5000;

/// Front matter keys already owned by Kite's top-level `Item` fields.
const CONSUMED: &[&str] = &[
    "title",
    "date",
    "updated",
    "published",
    "permalink",
    "id",
    "slug",
    "status",
    "created_at",
    "updated_at",
    "published_at",
    "deleted_at",
    "aliases",
    "locale",
    "lastmod",
    "draft",
];

/// Common Hexo / Hugo cover image keys mapped to `cover` when `cover` is absent.
const COVER_KEYS: &[&str] = &[
    "thumbnail",
    "index_img",
    "banner_img",
    "top_img",
    "featured_image",
    "banner",
];

/// `kite import` subcommands.
#[derive(Debug, Subcommand)]
pub enum ImportCmd {
    /// Import the content of a Hexo site
    Hexo {
        /// Path to the existing Hexo site (read-only)
        hexo_site: PathBuf,

        /// Destination Kite project directory (defaults to current directory)
        #[arg(default_value = ".")]
        dir: PathBuf,

        /// Write a GitHub Pages deploy workflow into a new project
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        workflow: bool,

        /// Have that workflow tell Explore after each deploy
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        ping: bool,
    },
}

pub fn run(cmd: ImportCmd, json: bool) -> ExitCode {
    match cmd {
        ImportCmd::Hexo {
            hexo_site,
            dir,
            workflow,
            ping,
        } => match run_hexo(&hexo_site, &dir, workflow, ping, json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("kite: {err:#}");
                ExitCode::FAILURE
            }
        },
    }
}

// ---------------------------------------------------------------------------
// API: POST /api/v1/import
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConflictMode {
    Skip,
    Overwrite,
    Rename,
}

#[derive(Debug, Default, Serialize)]
struct RestoredExtras {
    config: bool,
    static_files: usize,
    theme_files: usize,
    plugin_files: usize,
}

#[derive(Debug, Serialize)]
struct ApiImportReport {
    imported: Vec<ApiImportedItem>,
    updated: Vec<ApiImportedItem>,
    skipped: Vec<Skip>,
    restored: RestoredExtras,
}

#[derive(Debug, Serialize)]
struct ApiImportedItem {
    id: String,
    kind: String,
    slug: String,
    title: String,
    status: String,
    locator: String,
    assets: usize,
}

#[derive(Debug, Serialize)]
pub struct Skip {
    pub path: String,
    pub reason: String,
}

#[derive(Debug)]
enum ImportOutcome {
    Imported(ApiImportedItem),
    Updated(ApiImportedItem),
    Skipped(String),
}

#[derive(Default)]
struct Inventory {
    by_id: HashMap<String, (String, String, String)>, // id -> (kind, slug, locator)
    by_kind_slug: HashMap<(String, String), (String, String)>, // (kind, slug) -> (id, locator)
    locators: HashSet<String>,
}

impl Inventory {
    fn from_site(root: &Path, kinds: &[Kind]) -> Self {
        let (entries, _) = scan::scan(root, kinds);
        let mut inv = Self::default();
        for e in entries {
            inv.register(
                e.item.id.clone(),
                e.item.kind.clone(),
                e.item.slug.clone(),
                e.item.locator.clone(),
            );
        }
        inv
    }

    fn register(&mut self, id: String, kind: String, slug: String, locator: String) {
        self.by_id
            .insert(id.clone(), (kind.clone(), slug.clone(), locator.clone()));
        self.by_kind_slug
            .insert((kind, slug), (id, locator.clone()));
        self.locators.insert(locator);
    }

    fn slugs_for(&self, kind: &str) -> HashSet<String> {
        self.by_kind_slug
            .keys()
            .filter(|(k, _)| k == kind)
            .map(|(_, s)| s.clone())
            .collect()
    }
}

/// `POST /api/v1/import?kind=post&restore_config=true&conflict=skip`.
///
/// Accepts `multipart/form-data` with one or more `file` parts (`.md`,
/// `.markdown`, `.zip`, `.tar`, `.tar.gz`, `.tgz`, including nested Docker
/// backups like `posts.tar.gz.tar`). Supports both loose Markdown uploads and
/// full portable Kite site backup archives (restoring `kite.yaml`, `static/`,
/// `themes/`, `plugins/`, and multi-kind `content/` without touching `.kite/`
/// credentials).
pub async fn post(state: &State, headers: &HeaderMap, query: &str, body: Body) -> Response {
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }

    let project = state.project().await;
    let asked_kind = query_param(query, "kind").unwrap_or_else(|| "post".to_owned());
    let Some(default_kind) = project.kinds.iter().find(|k| k.kind == asked_kind).cloned() else {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            &format!("unknown kind: {asked_kind}"),
        );
    };

    let restore_config = match query_param(query, "restore_config").as_deref() {
        None | Some("") | Some("true") | Some("1") => true,
        Some("false") | Some("0") => false,
        Some(other) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "restore_config",
                &format!("expected true or false, got {other:?}"),
            );
        }
    };

    let conflict = match query_param(query, "conflict").as_deref() {
        None | Some("") | Some("skip") => ConflictMode::Skip,
        Some("overwrite") => ConflictMode::Overwrite,
        Some("rename") => ConflictMode::Rename,
        Some(other) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "conflict",
                &format!("expected skip, overwrite, or rename, got {other:?}"),
            );
        }
    };

    let uploads = match multipart::parts(headers, body, "file", MAX_IMPORT_BYTES).await {
        Ok(parts) => parts,
        Err(multipart::Why::TooLarge) => {
            return api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                "upload is too large (max 128 MB)",
            );
        }
        Err(multipart::Why::NoPart) => {
            return api::fail(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "upload one or more .md, .markdown, .zip, .tar, or .tar.gz files in the 'file' field",
            );
        }
    };

    let mut kinds = project.kinds.clone();
    let mut inv = Inventory::from_site(&project.root, &kinds);
    let mut imported = Vec::new();
    let mut updated = Vec::new();
    let mut skipped = Vec::new();
    let mut restored = RestoredExtras::default();
    let mut now_ms = now_millis();

    for (raw_name, bytes) in uploads {
        let base_name = raw_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(raw_name.as_str())
            .to_owned();
        if is_archive_name(&base_name) {
            let unpacked = match archive::unpack_archive(&bytes, MAX_ZIP_UNPACKED, MAX_ZIP_FILES) {
                Ok(files) => files,
                Err(reason) => {
                    skipped.push(Skip {
                        path: base_name,
                        reason,
                    });
                    continue;
                }
            };
            import_archive_tree(
                &project.root,
                &mut kinds,
                &default_kind,
                &unpacked,
                restore_config,
                conflict,
                &mut inv,
                &mut now_ms,
                &mut imported,
                &mut updated,
                &mut skipped,
                &mut restored,
            );
        } else if is_markdown(&base_name) {
            let stem = strip_md_ext(&base_name);
            let active_kind = kinds
                .iter()
                .find(|k| k.kind == default_kind.kind)
                .unwrap_or(&default_kind);
            match import_one_markdown(
                &project.root,
                active_kind,
                stem,
                &bytes,
                &[],
                conflict,
                &mut inv,
                &mut now_ms,
            ) {
                Ok(ImportOutcome::Imported(one)) => imported.push(one),
                Ok(ImportOutcome::Updated(one)) => updated.push(one),
                Ok(ImportOutcome::Skipped(reason)) => skipped.push(Skip {
                    path: base_name,
                    reason,
                }),
                Err(reason) => skipped.push(Skip {
                    path: base_name,
                    reason,
                }),
            }
        } else {
            skipped.push(Skip {
                path: base_name,
                reason: "unsupported file type (expected .md, .markdown, .zip, .tar, or .tar.gz)"
                    .to_owned(),
            });
        }
    }

    let changed = !imported.is_empty()
        || !updated.is_empty()
        || restored.config
        || restored.static_files > 0
        || restored.theme_files > 0
        || restored.plugin_files > 0;
    if changed {
        if let Err(err) = crate::site::reindex(&project.root).await {
            return internal(err);
        }
        // Force live project snapshot to observe restored kite.yaml / themes / plugins.
        let _ = state.project().await;
    }

    let report = ApiImportReport {
        imported,
        updated,
        skipped,
        restored,
    };
    match api::succeed(&report) {
        Ok(resp) => resp,
        Err(err) => internal(err.into()),
    }
}

fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        || lower.ends_with(".tar")
        || lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
}

/// Strips outer wrapper directories (such as a backup root folder or Docker's
/// `data/` prefix) when they enclose a Kite site layout (`kite.yaml`,
/// `kite-backup.json`, or `content/`).
fn normalize_archive_tree(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    let mut current: BTreeMap<String, Vec<u8>> = files.clone();
    for _ in 0..3 {
        let Some(first) = current.keys().next() else {
            break;
        };
        let Some((top, _)) = first.split_once('/') else {
            break;
        };
        let prefix = format!("{top}/");
        if !current.keys().all(|k| k.starts_with(&prefix)) {
            break;
        }
        let has_site_marker = current.keys().any(|k| {
            let rest = k.strip_prefix(&prefix).unwrap_or(k);
            rest == "kite.yaml"
                || rest == "kite-backup.json"
                || rest.starts_with("content/")
                || rest.starts_with("static/")
                || rest.starts_with("themes/")
                || rest.starts_with("plugins/")
        });
        if !has_site_marker {
            break;
        }
        current = current
            .into_iter()
            .map(|(k, v)| (k.strip_prefix(&prefix).unwrap_or(&k).to_owned(), v))
            .collect();
    }
    current
}

fn validate_config_yaml(bytes: &[u8]) -> Result<kite_site::config::Config, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let probe = std::env::temp_dir().join(format!("kite-cfg-probe-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&probe).map_err(|e| format!("create temp dir: {e}"))?;
    let res = std::fs::write(probe.join("kite.yaml"), bytes)
        .map_err(|e| format!("write temp kite.yaml: {e}"))
        .and_then(|()| kite_site::config::load(&probe).map_err(|e| e.0));
    let _ = std::fs::remove_dir_all(&probe);
    res
}

#[allow(clippy::too_many_arguments)]
fn import_archive_tree(
    root: &Path,
    kinds: &mut Vec<Kind>,
    default_kind: &Kind,
    raw_files: &BTreeMap<String, Vec<u8>>,
    restore_config: bool,
    conflict: ConflictMode,
    inv: &mut Inventory,
    now_ms: &mut u64,
    imported: &mut Vec<ApiImportedItem>,
    updated: &mut Vec<ApiImportedItem>,
    skipped: &mut Vec<Skip>,
    restored: &mut RestoredExtras,
) {
    let files = normalize_archive_tree(raw_files);

    // 1. Optionally restore site configuration, static assets, custom themes and plugins.
    // Never touch `.kite/`, `.git/`, or `public/`.
    if restore_config {
        if let Some(cfg_bytes) = files.get("kite.yaml") {
            match validate_config_yaml(cfg_bytes) {
                Ok(parsed_cfg) => {
                    if let Err(err) = write_atomically(root, "kite.yaml", cfg_bytes) {
                        skipped.push(Skip {
                            path: "kite.yaml".to_owned(),
                            reason: format!("write kite.yaml: {err}"),
                        });
                    } else {
                        restored.config = true;
                        if let Ok(new_kinds) = kite_site::types::kinds(&parsed_cfg) {
                            *kinds = new_kinds;
                            *inv = Inventory::from_site(root, kinds);
                        }
                    }
                }
                Err(reason) => {
                    skipped.push(Skip {
                        path: "kite.yaml".to_owned(),
                        reason: format!("invalid kite.yaml: {reason}"),
                    });
                }
            }
        }
        if let Some(lock_bytes) = files.get("kite.lock") {
            let _ = write_atomically(root, "kite.lock", lock_bytes);
        }
    }

    let mut content_buckets: HashMap<String, BTreeMap<String, Vec<u8>>> = HashMap::new();
    let mut loose_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    for (path, data) in &files {
        if path == "kite.yaml"
            || path == "kite.lock"
            || path == "kite-backup.json"
            || path.starts_with(".kite/")
            || path.starts_with(".git/")
            || path.starts_with("public/")
        {
            continue;
        }

        if path.starts_with("static/") {
            if restore_config && archive::valid_path(path) {
                match write_atomically(root, path, data) {
                    Ok(()) => restored.static_files += 1,
                    Err(err) => skipped.push(Skip {
                        path: path.clone(),
                        reason: format!("write {path}: {err}"),
                    }),
                }
            }
            continue;
        }
        if path.starts_with("themes/") {
            if restore_config && archive::valid_path(path) {
                match write_atomically(root, path, data) {
                    Ok(()) => restored.theme_files += 1,
                    Err(err) => skipped.push(Skip {
                        path: path.clone(),
                        reason: format!("write {path}: {err}"),
                    }),
                }
            }
            continue;
        }
        if path.starts_with("plugins/") {
            if restore_config && archive::valid_path(path) {
                match write_atomically(root, path, data) {
                    Ok(()) => restored.plugin_files += 1,
                    Err(err) => skipped.push(Skip {
                        path: path.clone(),
                        reason: format!("write {path}: {err}"),
                    }),
                }
            }
            continue;
        }

        // Route `content/<dir>/...` to the matching declared content kind.
        let mut matched_kind: Option<(String, String)> = None;
        for k in kinds.iter() {
            let dir = k.dir.trim_matches('/');
            let prefix = if dir.starts_with("content/") {
                format!("{dir}/")
            } else {
                format!("content/{dir}/")
            };
            if let Some(rel) = path.strip_prefix(&prefix) {
                matched_kind = Some((k.kind.clone(), rel.to_owned()));
                break;
            }
        }
        if let Some((kind_name, rel)) = matched_kind {
            content_buckets
                .entry(kind_name)
                .or_default()
                .insert(rel, data.clone());
        } else {
            loose_files.insert(path.clone(), data.clone());
        }
    }

    for k in kinds.iter() {
        if let Some(bucket) = content_buckets.get(&k.kind) {
            import_content_tree(
                root, k, bucket, conflict, inv, now_ms, imported, updated, skipped,
            );
        }
    }

    if !loose_files.is_empty() {
        let fallback = kinds
            .iter()
            .find(|k| k.kind == default_kind.kind)
            .unwrap_or(default_kind);
        import_content_tree(
            root,
            fallback,
            &loose_files,
            conflict,
            inv,
            now_ms,
            imported,
            updated,
            skipped,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn import_content_tree(
    root: &Path,
    kind: &Kind,
    files: &BTreeMap<String, Vec<u8>>,
    conflict: ConflictMode,
    inv: &mut Inventory,
    now_ms: &mut u64,
    imported: &mut Vec<ApiImportedItem>,
    updated: &mut Vec<ApiImportedItem>,
    skipped: &mut Vec<Skip>,
) {
    // Identify markdown sources first:
    // 1. Bundle markdown: `<dir>/index.md` -> sibling non-markdown files under `<dir>/` attach to it.
    // 2. Flat markdown: `<dir>/<stem>.md` -> sibling folder `<dir>/<stem>/` (Hexo style) attaches to it.
    let mut bundle_dirs: BTreeSet<String> = BTreeSet::new();
    let mut md_paths: Vec<String> = Vec::new();
    for path in files.keys() {
        let name = path.rsplit('/').next().unwrap_or(path);
        if name.starts_with('.') || name.eq_ignore_ascii_case("_index.md") {
            continue;
        }
        if is_markdown(name) {
            if name.eq_ignore_ascii_case("index.md")
                && let Some((dir, _)) = path.rsplit_once('/')
            {
                bundle_dirs.insert(dir.to_owned());
            }
            md_paths.push(path.clone());
        }
    }

    // Asset folders matching flat `<stem>.md` -> `<stem>/...`
    let mut flat_asset_dirs: HashMap<String, String> = HashMap::new();
    for path in &md_paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        if !name.eq_ignore_ascii_case("index.md") {
            let no_ext = strip_md_ext(path);
            flat_asset_dirs.insert(no_ext.to_owned(), path.clone());
        }
    }

    let mut attached_assets: HashMap<String, Vec<(String, &[u8])>> = HashMap::new();
    let mut claimed_files: HashSet<&str> = HashSet::new();

    for (path, data) in files {
        if md_paths.iter().any(|m| m == path) {
            continue;
        }
        let mut matched_owner: Option<(String, String)> = None;
        for bdir in &bundle_dirs {
            let prefix = format!("{bdir}/");
            if let Some(rel) = path.strip_prefix(&prefix) {
                let owner = format!("{bdir}/index.md");
                matched_owner = Some((owner, rel.to_owned()));
                break;
            }
        }
        if matched_owner.is_none() {
            for (adir, owner) in &flat_asset_dirs {
                let prefix = format!("{adir}/");
                if let Some(rel) = path.strip_prefix(&prefix) {
                    matched_owner = Some((owner.clone(), rel.to_owned()));
                    break;
                }
            }
        }
        if let Some((owner, rel)) = matched_owner {
            attached_assets
                .entry(owner)
                .or_default()
                .push((rel, data.as_slice()));
            claimed_files.insert(path.as_str());
        }
    }

    let mut effective_mds = Vec::new();
    for path in &md_paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        let inside_other_bundle = !name.eq_ignore_ascii_case("index.md")
            && bundle_dirs.iter().any(|bdir| {
                let prefix = format!("{bdir}/");
                path.starts_with(&prefix)
            });
        if inside_other_bundle {
            continue;
        }
        effective_mds.push(path.clone());
    }

    for md_path in effective_mds {
        let Some(bytes) = files.get(&md_path) else {
            continue;
        };
        let name = md_path.rsplit('/').next().unwrap_or(&md_path);
        let stem = if name.eq_ignore_ascii_case("index.md") {
            md_path
                .rsplit_once('/')
                .and_then(|(dir, _)| dir.rsplit('/').next())
                .unwrap_or("untitled")
        } else {
            strip_md_ext(name)
        };
        let assets = attached_assets
            .get(&md_path)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        match import_one_markdown(root, kind, stem, bytes, assets, conflict, inv, now_ms) {
            Ok(ImportOutcome::Imported(one)) => imported.push(one),
            Ok(ImportOutcome::Updated(one)) => updated.push(one),
            Ok(ImportOutcome::Skipped(reason)) => skipped.push(Skip {
                path: md_path,
                reason,
            }),
            Err(reason) => skipped.push(Skip {
                path: md_path,
                reason,
            }),
        }
    }

    for path in files.keys() {
        if !claimed_files.contains(path.as_str()) && !md_paths.iter().any(|m| m == path) {
            skipped.push(Skip {
                path: path.clone(),
                reason: "not a markdown post and not inside a post asset folder".to_owned(),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn import_one_markdown(
    root: &Path,
    kind: &Kind,
    fallback_stem: &str,
    bytes: &[u8],
    assets: &[(String, &[u8])],
    conflict: ConflictMode,
    inv: &mut Inventory,
    now_ms: &mut u64,
) -> Result<ImportOutcome, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "file is not valid UTF-8".to_owned())?;
    let (fm, raw_body) = parse_front_matter(text)?;
    let body = convert_asset_tags(&raw_body);
    let body_changed = body != raw_body;

    let title = first_non_empty(&[
        fm.string("title").as_deref(),
        first_heading(&body).as_deref(),
        Some(fallback_stem),
    ])
    .unwrap_or("Untitled")
    .to_owned();

    let fm_slug = fm.string("slug");
    let raw_slug = first_non_empty(&[fm_slug.as_deref(), Some(fallback_stem), Some(&title)])
        .unwrap_or("untitled");
    let desired_slug = slugify_or_clean(raw_slug);
    let raw_id = fm.string("id").unwrap_or_default();

    // Detect whether this item already exists (by id, or by (kind, slug)).
    let existing_by_id = if !raw_id.is_empty() {
        inv.by_id.get(&raw_id).cloned()
    } else {
        None
    };
    let existing_by_slug = inv
        .by_kind_slug
        .get(&(kind.kind.clone(), desired_slug.clone()))
        .cloned();
    let has_conflict = existing_by_id.is_some() || existing_by_slug.is_some();

    let (id, slug, locator, is_update, rewritten_identity) = if has_conflict {
        match conflict {
            ConflictMode::Skip => {
                return Ok(ImportOutcome::Skipped(format!(
                    "already exists ({})",
                    if !raw_id.is_empty() && existing_by_id.is_some() {
                        &raw_id
                    } else {
                        &desired_slug
                    }
                )));
            }
            ConflictMode::Overwrite => {
                if let Some((_ex_kind, ex_slug, ex_loc)) = existing_by_id {
                    let keep_slug = if !desired_slug.is_empty() {
                        desired_slug.clone()
                    } else {
                        ex_slug
                    };
                    (raw_id.clone(), keep_slug, ex_loc, true, false)
                } else {
                    let (ex_id, ex_loc) = existing_by_slug.unwrap();
                    let keep_id = if !raw_id.is_empty() {
                        raw_id.clone()
                    } else {
                        ex_id
                    };
                    (
                        keep_id,
                        desired_slug.clone(),
                        ex_loc,
                        true,
                        raw_id.is_empty(),
                    )
                }
            }
            ConflictMode::Rename => {
                let mut taken_slugs = inv.slugs_for(&kind.kind);
                let new_slug = claim_slug(&desired_slug, &mut taken_slugs);
                *now_ms += 1;
                let fresh_id = new_id(*now_ms);
                let loc = claim_locator(root, kind, &new_slug, &mut inv.locators);
                (fresh_id, new_slug, loc, false, true)
            }
        }
    } else {
        let mut taken_slugs = inv.slugs_for(&kind.kind);
        let claimed_slug = claim_slug(&desired_slug, &mut taken_slugs);
        let (final_id, minted) = if !raw_id.is_empty() {
            (raw_id.clone(), false)
        } else {
            *now_ms += 1;
            (new_id(*now_ms), true)
        };
        let loc = claim_locator(root, kind, &claimed_slug, &mut inv.locators);
        let identity_changed = minted || claimed_slug != desired_slug;
        (final_id, claimed_slug, loc, false, identity_changed)
    };

    let source = paths::source_path(kind, &locator);
    let status = resolve_status(&fm);

    // If the file is already native Kite Markdown (has id + slug, parses cleanly
    // through `kite_site::codec`, no identity rewrite and no Hexo tag rewrite),
    // write the original UTF-8 bytes verbatim so YAML comments, custom keys and
    // formatting survive a site migration with zero loss.
    let native_roundtrip = !rewritten_identity
        && !body_changed
        && !raw_id.is_empty()
        && fm_slug.is_some()
        && kite_site::item::decode(kind, &locator, &source, bytes).is_ok();

    let encoded: Vec<u8> = if native_roundtrip {
        bytes.to_vec()
    } else {
        let now_sec = (*now_ms / 1000) as i64;
        let published_at = fm
            .raw("published_at")
            .or_else(|| fm.raw("date"))
            .and_then(|s| parse_date_unix(&s));
        let created_at = fm
            .raw("created_at")
            .and_then(|s| parse_date_unix(&s))
            .or(published_at)
            .unwrap_or(now_sec);
        let updated_at = fm
            .raw("updated_at")
            .or_else(|| fm.raw("lastmod"))
            .or_else(|| fm.raw("updated"))
            .and_then(|s| parse_date_unix(&s))
            .unwrap_or(created_at);
        let deleted_at = fm.raw("deleted_at").and_then(|s| parse_date_unix(&s));

        let mut taxonomies = Vec::new();
        for tax in &kind.taxonomies {
            let vals = fm.strings(tax);
            if !vals.is_empty() {
                taxonomies.push((tax.clone(), vals));
            }
        }

        let aliases = fm.strings("aliases");
        let meta = fm.meta_entries(&kind.kind, &kind.taxonomies);

        let item = Item {
            path: source.clone(),
            locator: locator.clone(),
            kind: kind.kind.clone(),
            id: id.clone(),
            slug: slug.clone(),
            title: title.clone(),
            status: status.clone(),
            locale: fm.string("locale").unwrap_or_default(),
            aliases,
            taxonomies,
            meta,
            created_at,
            updated_at,
            published_at: if status == "published" || status == "scheduled" {
                published_at.or(Some(created_at))
            } else {
                published_at
            },
            published_at_nanos: 0,
            deleted_at,
            body: body.trim_matches(['\r', '\n']).to_owned(),
            revision: String::new(),
        };
        codec::encode_new(&item, &kind.taxonomies)
    };

    write_atomically(root, &source, &encoded).map_err(|err| format!("write {source}: {err}"))?;

    let mut written_files = 0usize;
    if !assets.is_empty() && kind.layout == Layout::Bundle {
        for (rel, data) in assets {
            if !archive::valid_path(rel) {
                continue;
            }
            let dest = format!("{locator}/{rel}");
            write_atomically(root, &dest, data).map_err(|err| format!("write {dest}: {err}"))?;
            written_files += 1;
        }
    }

    inv.register(id.clone(), kind.kind.clone(), slug.clone(), locator.clone());

    let entry = ApiImportedItem {
        id,
        kind: kind.kind.clone(),
        slug,
        title,
        status,
        locator,
        assets: written_files,
    };
    if is_update {
        Ok(ImportOutcome::Updated(entry))
    } else {
        Ok(ImportOutcome::Imported(entry))
    }
}

// ---------------------------------------------------------------------------
// CLI: kite import hexo <hexo-site> [dir]
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct HexoConfig {
    title: String,
    description: String,
    author: String,
    language: String,
    timezone: String,
    url: String,
    permalink: String,
    permalink_defaults: HashMap<String, String>,
    source_dir: String,
}

#[derive(Debug, Default, Serialize)]
struct HexoReport {
    posts: usize,
    drafts: usize,
    pages: usize,
    files: usize,
    aliases: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<Skip>,
}

fn read_hexo_config(root: &Path) -> anyhow::Result<HexoConfig> {
    let path = root.join("_config.yml");
    let data = match std::fs::read_to_string(&path) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!(
                "hexo: {} has no _config.yml; is it a Hexo site?",
                root.display()
            );
        }
        Err(err) => return Err(err.into()),
    };
    let doc: serde_yaml::Value = serde_yaml::from_str(kite_site::yaml::strip_bom(&data))
        .map_err(|err| anyhow::anyhow!("hexo: read _config.yml: {err}"))?;
    let map = doc.as_mapping();
    let get_str = |key: &str| -> String {
        map.and_then(|m| m.get(serde_yaml::Value::String(key.to_owned())))
            .and_then(yaml_scalar_string)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };

    let language = match map.and_then(|m| m.get(serde_yaml::Value::String("language".to_owned()))) {
        Some(serde_yaml::Value::Sequence(seq)) => seq
            .first()
            .and_then(yaml_scalar_string)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default(),
        Some(other) => yaml_scalar_string(other)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default(),
        None => String::new(),
    };

    let mut url = get_str("url").trim_end_matches('/').to_owned();
    let sub = get_str("root").trim_matches('/').to_owned();
    if !sub.is_empty() && !url.is_empty() && !url.ends_with(&format!("/{sub}")) {
        url.push('/');
        url.push_str(&sub);
    }

    let mut permalink_defaults = HashMap::new();
    if let Some(serde_yaml::Value::Mapping(defs)) =
        map.and_then(|m| m.get(serde_yaml::Value::String("permalink_defaults".to_owned())))
    {
        for (k, v) in defs {
            if let (Some(ks), Some(vs)) = (yaml_scalar_string(k), yaml_scalar_string(v)) {
                permalink_defaults.insert(ks, vs);
            }
        }
    }

    let desc = {
        let d = get_str("description");
        if d.is_empty() { get_str("subtitle") } else { d }
    };
    let permalink = {
        let p = get_str("permalink");
        if p.is_empty() {
            ":year/:month/:day/:title/".to_owned()
        } else {
            p
        }
    };
    let source_dir = {
        let s = get_str("source_dir").trim_matches('/').to_owned();
        if s.is_empty() { "source".to_owned() } else { s }
    };

    Ok(HexoConfig {
        title: get_str("title"),
        description: desc,
        author: get_str("author"),
        language,
        timezone: get_str("timezone"),
        url,
        permalink,
        permalink_defaults,
        source_dir,
    })
}

fn run_hexo(
    hexo_site: &Path,
    dir: &Path,
    workflow: bool,
    ping: bool,
    json: bool,
) -> anyhow::Result<()> {
    let from = std::path::absolute(hexo_site)?;
    let root = std::path::absolute(dir)?;
    if within(&root, &from) {
        anyhow::bail!(
            "import into a folder outside the Hexo site: kite import hexo {} <dir>",
            hexo_site.display()
        );
    }

    let cfg = read_hexo_config(&from)?;
    let mut created = false;
    if !root.join(kite_site::config::NAME).exists() {
        if !empty_dir(&root)? {
            anyhow::bail!(
                "{} holds files and is not a Kite project; import into an empty folder",
                root.display()
            );
        }
        let plan = init::Plan {
            root: root.clone(),
            title: cfg.title.clone(),
            base_url: cfg.url.clone(),
            language: cfg.language.clone(),
            description: cfg.description.clone(),
            author: cfg.author.clone(),
            timezone: cfg.timezone.clone(),
            workflow,
            ping: workflow && ping,
            git: false,
        }
        .filled();
        init::scaffold(&plan)?;
        created = true;
    }

    let report = import_hexo_into(&from, &root, &cfg)?;

    if json {
        #[derive(Serialize)]
        struct Out<'a> {
            root: String,
            created: bool,
            report: &'a HexoReport,
        }
        let text = serde_json::to_string_pretty(&Out {
            root: root.to_string_lossy().into_owned(),
            created,
            report: &report,
        })?;
        println!(
            "{}",
            text.replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
        );
        return Ok(());
    }

    println!("Imported from {} into {}", from.display(), root.display());
    println!(
        "  posts: {}, drafts: {}, pages: {}, files: {}, aliases: {}",
        report.posts, report.drafts, report.pages, report.files, report.aliases
    );
    if !report.tags.is_empty() {
        println!("\nItems still containing Hexo tags ({{% ... %}}):");
        for item in &report.tags {
            println!("  {item}");
        }
    }
    if !report.skipped.is_empty() {
        println!("\nSkipped:");
        for skip in &report.skipped {
            println!("  {}: {}", skip.path, skip.reason);
        }
    }
    Ok(())
}

fn import_hexo_into(from: &Path, root: &Path, cfg: &HexoConfig) -> anyhow::Result<HexoReport> {
    let source = from.join(cfg.source_dir.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !source.is_dir() {
        anyhow::bail!("hexo: {} has no {} folder", from.display(), cfg.source_dir);
    }

    let config = kite_site::config::load(root)?;
    let kinds = kite_site::types::kinds(&config)?;
    let post_kind = kinds
        .iter()
        .find(|k| k.kind == "post")
        .ok_or_else(|| anyhow::anyhow!("project has no 'post' content type"))?
        .clone();
    let page_kind = kinds
        .iter()
        .find(|k| k.kind == "page")
        .ok_or_else(|| anyhow::anyhow!("project has no 'page' content type"))?
        .clone();

    let (existing, _) = scan::scan(root, &kinds);
    let mut post_slugs: HashSet<String> = existing
        .iter()
        .filter(|e| e.item.kind == "post")
        .map(|e| e.item.slug.clone())
        .collect();
    let mut page_slugs: HashSet<String> = existing
        .iter()
        .filter(|e| e.item.kind == "page")
        .map(|e| e.item.slug.clone())
        .collect();
    let mut taken_locators: HashSet<String> =
        existing.iter().map(|e| e.item.locator.clone()).collect();

    let mut report = HexoReport::default();
    let mut now_ms = now_millis();

    // 1. _posts and _drafts
    for (folder, is_draft) in [("_posts", false), ("_drafts", true)] {
        let dir = source.join(folder);
        if !dir.is_dir() {
            continue;
        }
        let all_files = walk_files(&dir);
        let md_files: Vec<PathBuf> = all_files
            .iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_markdown)
            })
            .cloned()
            .collect();
        let asset_dirs: HashSet<PathBuf> = md_files.iter().map(|p| strip_ext_path(p)).collect();

        for src in &md_files {
            if is_inside_any(src, &dir, &asset_dirs) {
                continue;
            }
            match import_hexo_post(
                from,
                &dir,
                src,
                is_draft,
                root,
                &post_kind,
                cfg,
                &mut post_slugs,
                &mut taken_locators,
                &mut now_ms,
                &mut report,
            ) {
                Ok(()) => {}
                Err(reason) => report.skipped.push(Skip {
                    path: rel_slash(from, src),
                    reason,
                }),
            }
        }
        for file in &all_files {
            if md_files.contains(file) || is_inside_any(file, &dir, &asset_dirs) {
                continue;
            }
            report.skipped.push(Skip {
                path: rel_slash(from, file),
                reason: "not a post, and in no post's folder".to_owned(),
            });
        }
    }

    // 2. Pages and static files under source/ (outside _* folders)
    let mut static_files = Vec::new();
    let mut page_files = Vec::new();
    collect_hexo_pages(&source, &source, &mut page_files, &mut static_files);

    for (src, rel) in page_files {
        match import_hexo_page(
            &src,
            &rel,
            root,
            &page_kind,
            &mut page_slugs,
            &mut taken_locators,
            &mut now_ms,
            &mut report,
        ) {
            Ok(()) => {}
            Err(reason) => report.skipped.push(Skip {
                path: rel_slash(from, &src),
                reason,
            }),
        }
    }

    for (src, rel) in static_files {
        let dest = format!("static/{rel}");
        if root.join(&dest).exists() {
            report.skipped.push(Skip {
                path: format!("{}/{rel}", cfg.source_dir),
                reason: format!("{dest} already exists"),
            });
            continue;
        }
        let bytes = std::fs::read(&src)?;
        write_atomically(root, &dest, &bytes)?;
        report.files += 1;
    }

    report.tags.sort();
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn import_hexo_post(
    from: &Path,
    dir: &Path,
    src: &Path,
    is_draft: bool,
    root: &Path,
    post_kind: &Kind,
    cfg: &HexoConfig,
    post_slugs: &mut HashSet<String>,
    taken_locators: &mut HashSet<String>,
    now_ms: &mut u64,
    report: &mut HexoReport,
) -> Result<(), String> {
    let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
    let (fm, raw_body) = parse_front_matter(&raw)?;
    let body = convert_asset_tags(&raw_body);

    let rel_with_ext = rel_slash(dir, src);
    let rel = strip_md_ext(&rel_with_ext);
    let name = rel.rsplit('/').next().unwrap_or(rel);

    let title = fm
        .string("title")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| name.to_owned());
    let status = if is_draft || fm.is_false("published") || fm.is_true("draft") {
        "draft"
    } else {
        "published"
    };
    let slug_base: String = name.split_whitespace().collect::<Vec<_>>().join("-");
    let slug = claim_slug(&slug_base, post_slugs);

    let published = match fm.raw("date") {
        Some(raw_date) if !raw_date.is_empty() => Some(
            parse_date_unix(&raw_date).ok_or_else(|| format!("date {raw_date:?} is not a date"))?,
        ),
        _ => std::fs::metadata(src)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64),
    };
    let updated = match fm.raw("updated") {
        Some(raw_date) if !raw_date.is_empty() => Some(
            parse_date_unix(&raw_date)
                .ok_or_else(|| format!("updated {raw_date:?} is not a date"))?,
        ),
        _ => None,
    };

    let created_at = published.unwrap_or((*now_ms / 1000) as i64);
    let updated_at = updated.unwrap_or(created_at);

    let mut taxonomies = Vec::new();
    let tags = fm.strings("tags");
    if !tags.is_empty() {
        taxonomies.push(("tags".to_owned(), tags));
    }
    let cats = fm.strings("categories");
    if !cats.is_empty() {
        taxonomies.push(("categories".to_owned(), cats));
    }

    let mut aliases = Vec::new();
    if status == "published" {
        if let Some(custom) = fm.string("permalink").filter(|s| !s.is_empty()) {
            aliases.push(format!("/{}", custom.trim_start_matches('/')));
        } else if let Some(pub_ts) = published
            && let Some(old) = hexo_permalink(cfg, rel, name, pub_ts, &fm)
        {
            aliases.push(old);
        }
    }
    report.aliases += aliases.len();

    let locator = claim_locator(root, post_kind, &slug, taken_locators);
    let source_path = paths::source_path(post_kind, &locator);
    *now_ms += 1;

    let item = Item {
        path: source_path.clone(),
        locator: locator.clone(),
        kind: "post".to_owned(),
        id: new_id(*now_ms),
        slug,
        title,
        status: status.to_owned(),
        locale: String::new(),
        aliases,
        taxonomies,
        meta: fm.meta_entries("post", &post_kind.taxonomies),
        created_at,
        updated_at,
        published_at: if status == "published" {
            published
        } else {
            None
        },
        published_at_nanos: 0,
        deleted_at: None,
        body: body.trim_matches(['\r', '\n']).to_owned(),
        revision: String::new(),
    };

    let encoded = codec::encode_new(&item, &post_kind.taxonomies);
    write_atomically(root, &source_path, &encoded)
        .map_err(|e| format!("write {source_path}: {e}"))?;

    if has_hexo_tag(&item.body) {
        report.tags.push(locator.clone());
    }
    if is_draft {
        report.drafts += 1;
    } else {
        report.posts += 1;
    }

    // Copy sibling asset folder `<stem>/` into the bundle
    let asset_dir = strip_ext_path(src);
    if asset_dir.is_dir() && post_kind.layout == Layout::Bundle {
        for asset in walk_files(&asset_dir) {
            let rel_asset = rel_slash(&asset_dir, &asset);
            let dest = format!("{locator}/{rel_asset}");
            if root.join(&dest).exists() {
                report.skipped.push(Skip {
                    path: rel_slash(from, &asset),
                    reason: format!("{dest} already exists"),
                });
                continue;
            }
            let bytes = std::fs::read(&asset).map_err(|e| e.to_string())?;
            write_atomically(root, &dest, &bytes).map_err(|e| format!("write {dest}: {e}"))?;
            report.files += 1;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_hexo_page(
    src: &Path,
    rel: &str,
    root: &Path,
    page_kind: &Kind,
    page_slugs: &mut HashSet<String>,
    taken_locators: &mut HashSet<String>,
    now_ms: &mut u64,
    report: &mut HexoReport,
) -> Result<(), String> {
    let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
    let (fm, raw_body) = parse_front_matter(&raw)?;
    let body = convert_asset_tags(&raw_body);

    let stem = strip_md_ext(rel);
    let (base_slug, old) = if stem == "index" {
        ("home".to_owned(), String::new())
    } else if let Some(prefix) = stem.strip_suffix("/index") {
        (prefix.to_owned(), format!("/{prefix}/"))
    } else {
        (stem.to_owned(), format!("/{stem}.html"))
    };

    let slug = claim_slug(&base_slug, page_slugs);
    let title = fm
        .string("title")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| base_slug.rsplit('/').next().unwrap_or("page").to_owned());
    let status = if fm.is_false("published") || fm.is_true("draft") {
        "draft"
    } else {
        "published"
    };

    let mut aliases = Vec::new();
    if !old.is_empty() && old != format!("/{slug}/") {
        aliases.push(old);
        report.aliases += 1;
    }

    let published = match fm.raw("date") {
        Some(raw_date) if !raw_date.is_empty() => Some(
            parse_date_unix(&raw_date).ok_or_else(|| format!("date {raw_date:?} is not a date"))?,
        ),
        _ => None,
    };
    let updated = match fm.raw("updated") {
        Some(raw_date) if !raw_date.is_empty() => Some(
            parse_date_unix(&raw_date)
                .ok_or_else(|| format!("updated {raw_date:?} is not a date"))?,
        ),
        _ => None,
    };
    let created_at = published.unwrap_or((*now_ms / 1000) as i64);
    let updated_at = updated.unwrap_or(created_at);

    let locator = claim_locator(root, page_kind, &slug, taken_locators);
    let source_path = paths::source_path(page_kind, &locator);
    *now_ms += 1;

    let item = Item {
        path: source_path.clone(),
        locator: locator.clone(),
        kind: "page".to_owned(),
        id: new_id(*now_ms),
        slug,
        title,
        status: status.to_owned(),
        locale: String::new(),
        aliases,
        taxonomies: Vec::new(),
        meta: fm.meta_entries("page", &page_kind.taxonomies),
        created_at,
        updated_at,
        published_at: if status == "published" {
            published
        } else {
            None
        },
        published_at_nanos: 0,
        deleted_at: None,
        body: body.trim_matches(['\r', '\n']).to_owned(),
        revision: String::new(),
    };

    let encoded = codec::encode_new(&item, &page_kind.taxonomies);
    write_atomically(root, &source_path, &encoded)
        .map_err(|e| format!("write {source_path}: {e}"))?;

    if has_hexo_tag(&item.body) {
        report.tags.push(locator);
    }
    report.pages += 1;
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared front matter, date, permalink & Hexo tag helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FrontMatter {
    keys: Vec<String>,
    values: HashMap<String, serde_yaml::Value>,
    raws: HashMap<String, String>,
}

impl FrontMatter {
    fn string(&self, key: &str) -> Option<String> {
        self.raws.get(key).filter(|s| !s.is_empty()).cloned()
    }

    fn raw(&self, key: &str) -> Option<String> {
        self.raws.get(key).cloned()
    }

    fn is_false(&self, key: &str) -> bool {
        matches!(self.values.get(key), Some(serde_yaml::Value::Bool(false)))
    }

    fn is_true(&self, key: &str) -> bool {
        matches!(self.values.get(key), Some(serde_yaml::Value::Bool(true)))
    }

    fn strings(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(val) = self.values.get(key) {
            collect_strings(val, &mut out);
        }
        out
    }

    fn meta_entries(&self, kind: &str, taxonomies: &[String]) -> Vec<(String, serde_yaml::Value)> {
        let mut out: Vec<(String, serde_yaml::Value)> = Vec::new();
        for key in &self.keys {
            if CONSUMED.contains(&key.as_str()) {
                continue;
            }
            if taxonomies.iter().any(|t| t == key) {
                continue;
            }
            if key == "layout" && self.raws.get(key).is_some_and(|v| v == kind) {
                continue;
            }
            if let Some(val) = self.values.get(key) {
                out.push((key.clone(), val.clone()));
            }
        }
        if !out.iter().any(|(k, _)| k == "description")
            && let Some(excerpt) = self.string("excerpt")
        {
            out.retain(|(k, _)| k != "excerpt");
            out.push(("description".to_owned(), serde_yaml::Value::String(excerpt)));
        }
        if !out.iter().any(|(k, _)| k == "cover") {
            let mut found = None;
            for key in COVER_KEYS {
                if let Some(val) = self.string(key) {
                    found = Some(val);
                    break;
                }
            }
            if found.is_none() {
                let photos = self.strings("photos");
                if let Some(first) = photos.into_iter().next() {
                    found = Some(first);
                }
            }
            if let Some(cover) = found {
                out.push(("cover".to_owned(), serde_yaml::Value::String(cover)));
            }
        }
        out
    }
}

fn parse_front_matter(text: &str) -> Result<(FrontMatter, String), String> {
    let normalized = kite_site::yaml::strip_bom(text).replace("\r\n", "\n");
    let Some((front, body)) = split_front_matter(&normalized) else {
        return Ok((FrontMatter::default(), normalized));
    };
    let doc: serde_yaml::Value =
        serde_yaml::from_str(&front).map_err(|err| format!("front matter: {err}"))?;
    if doc.is_null() {
        return Ok((FrontMatter::default(), body));
    }
    let Some(map) = doc.as_mapping() else {
        return Err("front matter is not a mapping".to_owned());
    };
    let mut fm = FrontMatter::default();
    for (k, v) in map {
        let Some(key) = yaml_scalar_string(k) else {
            continue;
        };
        if let Some(raw) = yaml_scalar_string(v) {
            fm.raws.insert(key.clone(), raw.trim().to_owned());
        }
        fm.keys.push(key.clone());
        fm.values.insert(key, v.clone());
    }
    Ok((fm, body))
}

fn split_front_matter(text: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = usize::from(!lines.is_empty() && is_fence(lines[0]));
    for i in start..lines.len() {
        if !is_fence(lines[i]) {
            continue;
        }
        let front: String = lines[start..i].concat();
        let body: String = lines[i + 1..].concat();
        if start == 0 {
            let probe: Result<serde_yaml::Mapping, _> = serde_yaml::from_str(&front);
            if probe.map(|m| m.is_empty()).unwrap_or(true) {
                return None;
            }
        }
        return Some((front, body));
    }
    None
}

fn is_fence(line: &str) -> bool {
    let trimmed = line.trim_end_matches('\n');
    trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'-')
}

fn yaml_scalar_string(val: &serde_yaml::Value) -> Option<String> {
    match val {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn collect_strings(val: &serde_yaml::Value, out: &mut Vec<String>) {
    match val {
        serde_yaml::Value::Null => {}
        serde_yaml::Value::Sequence(seq) => {
            for item in seq {
                collect_strings(item, out);
            }
        }
        other => {
            if let Some(s) = yaml_scalar_string(other) {
                let t = s.trim();
                if !t.is_empty() && !out.iter().any(|existing| existing == t) {
                    out.push(t.to_owned());
                }
            }
        }
    }
}

fn parse_date_unix(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp());
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%:z", "%Y-%m-%d %H:%M:%S %z"] {
        if let Ok(dt) = DateTime::parse_from_str(s, fmt) {
            return Some(dt.timestamp());
        }
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|dt| dt.timestamp())
                .or_else(|| Some(naive.and_utc().timestamp()));
        }
    }
    for fmt in ["%Y-%m-%d", "%Y/%m/%d"] {
        if let Ok(date) = NaiveDate::parse_from_str(s, fmt)
            && let Some(naive) = date.and_hms_opt(0, 0, 0)
        {
            return Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|dt| dt.timestamp())
                .or_else(|| Some(naive.and_utc().timestamp()));
        }
    }
    None
}

fn hexo_permalink(
    cfg: &HexoConfig,
    rel: &str,
    name: &str,
    unix_ts: i64,
    fm: &FrontMatter,
) -> Option<String> {
    let dt = Utc
        .timestamp_opt(unix_ts, 0)
        .single()?
        .with_timezone(&Local);
    let mut out = String::with_capacity(cfg.permalink.len() + 32);
    let bytes = cfg.permalink.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_lowercase() || bytes[end] == b'_') {
                end += 1;
            }
            if end > start {
                let key = &cfg.permalink[start..end];
                let replacement = match key {
                    "year" => format!("{:04}", dt.year()),
                    "month" => format!("{:02}", dt.month()),
                    "i_month" => format!("{}", dt.month()),
                    "day" => format!("{:02}", dt.day()),
                    "i_day" => format!("{}", dt.day()),
                    "hour" => format!("{:02}", dt.hour()),
                    "minute" => format!("{:02}", dt.minute()),
                    "second" => format!("{:02}", dt.second()),
                    "title" => rel.to_owned(),
                    "name" => name.to_owned(),
                    "post_title" => fm.string("title").unwrap_or_else(|| name.to_owned()),
                    "category" => {
                        let cats = fm.strings("categories");
                        if let Some(first) = cats.first() {
                            first.split_whitespace().collect::<Vec<_>>().join("-")
                        } else if let Some(def) = cfg.permalink_defaults.get(key) {
                            def.clone()
                        } else {
                            "uncategorized".to_owned()
                        }
                    }
                    other => {
                        if let Some(val) = fm.string(other) {
                            val
                        } else {
                            cfg.permalink_defaults.get(other)?.clone()
                        }
                    }
                };
                out.push_str(&replacement);
                i = end;
                continue;
            }
        }
        let ch = cfg.permalink[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    Some(format!("/{}", out.trim_start_matches('/')))
}

fn convert_asset_tags(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(open) = rest.find("{%") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find("%}") else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = after[..close].trim();
        let original = &rest[open..open + 2 + close + 2];
        if let Some(replaced) = rewrite_asset_tag(inner) {
            out.push_str(&replaced);
        } else {
            out.push_str(original);
        }
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    out
}

fn rewrite_asset_tag(inner: &str) -> Option<String> {
    let (kind, rest) = if let Some(r) = inner.strip_prefix("asset_img") {
        ("img", r)
    } else if let Some(r) = inner.strip_prefix("asset_link") {
        ("link", r)
    } else {
        ("path", inner.strip_prefix("asset_path")?)
    };
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let args = split_tag_args(rest);
    let name = args.first()?;
    let title = args[1..].join(" ");
    let dest = if name.contains([' ', '(', ')']) {
        format!("<{name}>")
    } else {
        name.clone()
    };
    Some(match kind {
        "img" => format!("![{title}]({dest})"),
        "link" => {
            let label = if title.is_empty() {
                name.as_str()
            } else {
                title.as_str()
            };
            format!("[{label}]({dest})")
        }
        _ => name.clone(),
    })
}

fn split_tag_args(mut s: &str) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let first = s.as_bytes()[0];
        if (first == b'"' || first == b'\'')
            && let Some(end) = s[1..].find(first as char)
        {
            out.push(s[1..1 + end].to_owned());
            s = &s[2 + end..];
            continue;
        }
        match s.find(char::is_whitespace) {
            Some(at) => {
                out.push(s[..at].to_owned());
                s = &s[at..];
            }
            None => {
                out.push(s.to_owned());
                break;
            }
        }
    }
    out
}

fn has_hexo_tag(body: &str) -> bool {
    let mut rest = body;
    while let Some(open) = rest.find("{%") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("%}") else {
            break;
        };
        let inner = after[..close].trim_start_matches('-').trim_start();
        if inner
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            return true;
        }
        rest = &after[close + 2..];
    }
    false
}

fn resolve_status(fm: &FrontMatter) -> String {
    if let Some(status) = fm.string("status") {
        let lower = status.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "draft" | "published" | "scheduled" | "archived"
        ) {
            return lower;
        }
    }
    if fm.is_true("draft") || fm.is_false("published") {
        return "draft".to_owned();
    }
    "published".to_owned()
}

fn first_heading(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let title = rest.trim().trim_end_matches('#').trim();
            if !title.is_empty() {
                return Some(title.to_owned());
            }
        }
    }
    None
}

fn first_non_empty<'a>(candidates: &[Option<&'a str>]) -> Option<&'a str> {
    candidates
        .iter()
        .flatten()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
}

fn slugify_or_clean(raw: &str) -> String {
    let slug = paths::slugify(raw);
    if !slug.is_empty() {
        return slug;
    }
    let clean: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_whitespace() || c == '/' || c == '\\' {
                '-'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim_matches('-').to_owned();
    if clean.is_empty() {
        "untitled".to_owned()
    } else {
        clean
    }
}

fn claim_slug(base: &str, taken: &mut HashSet<String>) -> String {
    let base = base.trim_matches('/');
    let base = if base.is_empty() { "untitled" } else { base };
    let mut candidate = base.to_owned();
    let mut n = 2usize;
    while taken.contains(&candidate) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(candidate.clone());
    candidate
}

fn claim_locator(root: &Path, kind: &Kind, slug: &str, taken: &mut HashSet<String>) -> String {
    let make = |name: &str| match kind.layout {
        Layout::Bundle => format!("content/{}/{}", kind.dir.trim_matches('/'), name),
        Layout::Single => format!("content/{}/{}.md", kind.dir.trim_matches('/'), name),
    };
    let mut candidate = make(slug);
    let mut n = 2usize;
    while taken.contains(&candidate) || root.join(&candidate).exists() {
        candidate = make(&format!("{slug}-{n}"));
        n += 1;
    }
    taken.insert(candidate.clone());
    candidate
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(v.to_owned());
        }
    }
    None
}

fn is_markdown(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn strip_md_ext(path: &str) -> &str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".markdown") {
        &path[..path.len() - ".markdown".len()]
    } else if lower.ends_with(".md") {
        &path[..path.len() - ".md".len()]
    } else {
        path
    }
}

fn strip_ext_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    PathBuf::from(strip_md_ext(&s))
}

fn rel_slash(base: &Path, p: &Path) -> String {
    let rel = p.strip_prefix(base).unwrap_or(p);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn within(path: &Path, dir: &Path) -> bool {
    path == dir || path.starts_with(dir)
}

fn empty_dir(dir: &Path) -> anyhow::Result<bool> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(true);
    };
    for entry in entries {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with('.') {
            return Ok(false);
        }
    }
    Ok(true)
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<_> = entries.flatten().collect();
        children.sort_by_key(|e| e.file_name());
        for entry in children {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                visit(&path, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
    visit(dir, &mut out);
    out
}

fn is_inside_any(file: &Path, stop: &Path, dirs: &HashSet<PathBuf>) -> bool {
    let mut cur = file.parent();
    while let Some(parent) = cur {
        if parent == stop {
            return false;
        }
        if dirs.contains(parent) {
            return true;
        }
        cur = parent.parent();
    }
    false
}

fn collect_hexo_pages(
    root: &Path,
    dir: &Path,
    pages: &mut Vec<(PathBuf, String)>,
    static_files: &mut Vec<(PathBuf, String)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = entries.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        if name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_hexo_pages(root, &path, pages, static_files);
            continue;
        }
        let rel = rel_slash(root, &path);
        if is_markdown(&name) {
            pages.push((path, rel));
        } else {
            static_files.push((path, rel));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexo_asset_tags_convert_to_markdown() {
        assert_eq!(
            convert_asset_tags("see {% asset_img cover.png My cover %} here"),
            "see ![My cover](cover.png) here"
        );
        assert_eq!(
            convert_asset_tags("{% asset_link \"tide table.pdf\" Tide Table %}"),
            "[Tide Table](<tide table.pdf>)"
        );
        assert_eq!(
            convert_asset_tags("{% asset_path photo.jpg %}"),
            "photo.jpg"
        );
        assert!(has_hexo_tag("hello {% note info %} text"));
        assert!(!has_hexo_tag("plain markdown"));
    }

    #[test]
    fn hexo_fenceless_front_matter_parses() {
        let raw =
            "title: Hello Hexo\ndate: 2025-05-01 10:20:30\ntags:\n  - rust\n---\n\nBody text.\n";
        let (fm, body) = parse_front_matter(raw).unwrap();
        assert_eq!(fm.string("title").as_deref(), Some("Hello Hexo"));
        assert_eq!(fm.strings("tags"), vec!["rust"]);
        assert_eq!(body.trim(), "Body text.");
    }

    #[test]
    fn hexo_site_imports_posts_drafts_pages_assets_and_aliases() {
        let hexo_dir = tempfile::tempdir().unwrap();
        let kite_dir = tempfile::tempdir().unwrap();

        std::fs::write(
            hexo_dir.path().join("_config.yml"),
            "title: Old Blog\nurl: https://old.example.com\nlanguage: zh-CN\npermalink: :year/:month/:day/:title/\n",
        )
        .unwrap();
        std::fs::create_dir_all(hexo_dir.path().join("source/_posts/hello")).unwrap();
        std::fs::write(
            hexo_dir.path().join("source/_posts/hello.md"),
            "---\ntitle: First Post\ndate: 2025-03-04 08:00:00\ntags: [rust, hexo]\n---\n\nPic: {% asset_img pic.png Alt %}\n",
        )
        .unwrap();
        std::fs::write(
            hexo_dir.path().join("source/_posts/hello/pic.png"),
            b"png-bytes",
        )
        .unwrap();
        std::fs::create_dir_all(hexo_dir.path().join("source/_drafts")).unwrap();
        std::fs::write(
            hexo_dir.path().join("source/_drafts/wip.md"),
            "---\ntitle: Work In Progress\n---\n\nDraft {% note %} tag.\n",
        )
        .unwrap();
        std::fs::create_dir_all(hexo_dir.path().join("source/about")).unwrap();
        std::fs::write(
            hexo_dir.path().join("source/about/index.md"),
            "---\ntitle: About\n---\n\nAbout me.\n",
        )
        .unwrap();
        std::fs::write(hexo_dir.path().join("source/robots.txt"), "User-agent: *\n").unwrap();

        run_hexo(hexo_dir.path(), kite_dir.path(), false, false, false).unwrap();

        assert!(kite_dir.path().join("kite.yaml").is_file());
        assert!(
            kite_dir
                .path()
                .join("content/posts/hello/index.md")
                .is_file()
        );
        assert!(
            kite_dir
                .path()
                .join("content/posts/hello/pic.png")
                .is_file()
        );
        assert!(kite_dir.path().join("content/posts/wip/index.md").is_file());
        assert!(kite_dir.path().join("content/pages/about.md").is_file());
        assert!(kite_dir.path().join("static/robots.txt").is_file());

        let post_md =
            std::fs::read_to_string(kite_dir.path().join("content/posts/hello/index.md")).unwrap();
        assert!(post_md.contains("![Alt](pic.png)"), "{post_md}");
        assert!(post_md.contains("/2025/03/04/hello/"), "{post_md}");
    }

    #[test]
    fn api_import_handles_plain_md_zip_bundle_and_full_site_restore() {
        let dir = tempfile::tempdir().unwrap();
        let plan = init::Plan {
            root: dir.path().to_path_buf(),
            title: "Test".into(),
            base_url: "http://localhost:1717".into(),
            language: "en".into(),
            description: String::new(),
            author: String::new(),
            timezone: String::new(),
            workflow: false,
            ping: false,
            git: false,
        }
        .filled();
        init::scaffold(&plan).unwrap();

        let config = kite_site::config::load(dir.path()).unwrap();
        let mut kinds = kite_site::types::kinds(&config).unwrap();
        let post_kind = kinds.iter().find(|k| k.kind == "post").unwrap().clone();

        let mut inv = Inventory::from_site(dir.path(), &kinds);
        let mut now_ms = now_millis();

        // 1. Plain markdown without front matter derives title from # Heading
        let outcome = import_one_markdown(
            dir.path(),
            &post_kind,
            "my-note",
            b"# Hello World\n\nJust markdown.\n",
            &[],
            ConflictMode::Skip,
            &mut inv,
            &mut now_ms,
        )
        .unwrap();
        let ImportOutcome::Imported(one) = outcome else {
            panic!("expected Imported");
        };
        assert_eq!(one.title, "Hello World");
        assert_eq!(one.slug, "my-note");
        assert!(
            dir.path()
                .join(paths::source_path(&post_kind, &one.locator))
                .is_file()
        );

        // 2. Full portable backup (with wrapper `data/` prefix, kite.yaml, Chinese post, page, static)
        let mut backup_entries = BTreeMap::new();
        backup_entries.insert(
            "data/kite.yaml".to_owned(),
            b"site:\n  title: Moved Blog\n  baseURL: https://moved.example.com\n".to_vec(),
        );
        backup_entries.insert(
            "data/content/posts/019cacb9/index.md".to_owned(),
            "---\nid: 01M4TTTWQ0SH40XHCKTR88EGGQ\ntitle: DDOS防护\nslug: 019cacb9\nstatus: published\ncreated_at: 2026-10-13T14:32:02Z\npublished_at: 2024-10-04T20:46:00Z\naliases:\n  - /archives/019cacb9\ncover: https://example.com/c.png\n---\n\n正文内容\n"
                .as_bytes()
                .to_vec(),
        );
        backup_entries.insert(
            "data/content/posts/019cacb9/pic.png".to_owned(),
            b"png".to_vec(),
        );
        backup_entries.insert(
            "data/content/pages/about.md".to_owned(),
            b"---\nid: 01M4TTTWQ0SH40XHCKTR88EGGR\ntitle: About Me\nslug: about\nstatus: published\n---\n\nHi\n"
                .to_vec(),
        );
        backup_entries.insert(
            "data/static/robots.txt".to_owned(),
            b"User-agent: *\n".to_vec(),
        );

        let mut imported = Vec::new();
        let mut updated = Vec::new();
        let mut skipped = Vec::new();
        let mut restored = RestoredExtras::default();
        import_archive_tree(
            dir.path(),
            &mut kinds,
            &post_kind,
            &backup_entries,
            true,
            ConflictMode::Skip,
            &mut inv,
            &mut now_ms,
            &mut imported,
            &mut updated,
            &mut skipped,
            &mut restored,
        );

        assert!(restored.config);
        assert_eq!(restored.static_files, 1);
        assert_eq!(imported.len(), 2);
        assert!(updated.is_empty());
        assert!(skipped.is_empty());
        assert!(dir.path().join("content/posts/019cacb9/pic.png").is_file());
        assert!(dir.path().join("content/pages/about.md").is_file());
        assert!(dir.path().join("static/robots.txt").is_file());
        let restored_cfg = std::fs::read_to_string(dir.path().join("kite.yaml")).unwrap();
        assert!(restored_cfg.contains("Moved Blog"));

        // 3. Re-importing same backup with ConflictMode::Skip is idempotent (0 duplicates)
        let mut imported2 = Vec::new();
        let mut updated2 = Vec::new();
        let mut skipped2 = Vec::new();
        let mut restored2 = RestoredExtras::default();
        import_archive_tree(
            dir.path(),
            &mut kinds,
            &post_kind,
            &backup_entries,
            false,
            ConflictMode::Skip,
            &mut inv,
            &mut now_ms,
            &mut imported2,
            &mut updated2,
            &mut skipped2,
            &mut restored2,
        );
        assert!(imported2.is_empty());
        assert!(updated2.is_empty());
        assert_eq!(skipped2.len(), 2);

        // 4. Re-importing with ConflictMode::Overwrite updates existing items cleanly
        let mut imported3 = Vec::new();
        let mut updated3 = Vec::new();
        let mut skipped3 = Vec::new();
        let mut restored3 = RestoredExtras::default();
        import_archive_tree(
            dir.path(),
            &mut kinds,
            &post_kind,
            &backup_entries,
            false,
            ConflictMode::Overwrite,
            &mut inv,
            &mut now_ms,
            &mut imported3,
            &mut updated3,
            &mut skipped3,
            &mut restored3,
        );
        assert!(imported3.is_empty());
        assert_eq!(updated3.len(), 2);
        assert!(skipped3.is_empty());
    }
}
