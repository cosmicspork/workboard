//! Tracon's replicated plugin data (`replica = "snapshot"` in
//! `tracon-plugin.toml`): one node of a channel owns Workboard's data, and
//! the channel's other nodes keep a read copy and send writes to the owner.
//!
//! The owner runs [`export`] (`workboard export --data <dir> --out <dir>`)
//! after a write settles and every ten minutes, and sends what it wrote to
//! the other nodes. They start `serve --read-only` on their copy, which
//! answers reads and refuses every write ([`READ_ONLY`]). The same snapshot
//! is what a move of the data to another node hands over, so it holds
//! everything the board needs to be served, and nothing that belongs to the
//! node that took it.

use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::config::PluginConfig;
use crate::model::Board;
use crate::store::{self, DATABASE, SCHEMA};

/// What a write answers on a read copy.
pub const READ_ONLY: &str = "This Workboard is a read copy: another Tracon node on this channel owns its data, so nothing can be changed here. Make the change on the node that owns the data (Settings > Channels > Plugins names it), or through Workboard's tools, which Tracon sends to that node.";

/// The schema version that added following Tracon's events to `tracon_sync`.
const FOLLOWING_SINCE: u32 = 4;

/// The most an export may write: a snapshot holds at most 64 MiB.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Write a consistent copy of the data in `data` into `out`, an empty
/// directory, and return its data schema version:
///
/// - `workboard.sqlite3`, copied with `VACUUM INTO`, which reads one
///   transaction's view of the database, so `serve` may keep running. The
///   copy is in rollback-journal mode with no sidecars, so a read-only open
///   needs nothing beside it. Following Tracon's events (the cursor and how
///   following goes) is cleared from it: that is the owner's connection to
///   its own node, not board data, and a node the data moves to starts
///   following afresh.
/// - `plugin.toml`, when the instance has one, with its `jira_site` and
///   `jira_profile`: a read copy needs the site for browse links, and a
///   node the data moves to keeps refreshing with the same settings. Neither
///   is a secret; the credential stays in the node.
///
/// Data with no database yet exports an empty board, and creates none in
/// `data`. Nothing there changes, beyond SQLite checkpointing a WAL that no
/// running `serve` holds, as `serve` would on closing.
pub fn export(data: &Path, out: &Path) -> Result<u32> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    if std::fs::read_dir(out)
        .with_context(|| format!("reading {}", out.display()))?
        .next()
        .is_some()
    {
        bail!(
            "{} is not empty; export writes into an empty directory",
            out.display()
        );
    }
    let config = PluginConfig::load(&data.join("plugin.toml"))?;
    let copy = out.join(DATABASE);
    let copy_text = copy
        .to_str()
        .with_context(|| format!("{} is not UTF-8", copy.display()))?;

    let source = data.join(DATABASE);
    if source.is_file() {
        // Read-write so that SQLite can read a WAL database with `serve`
        // running, as one more reader; without CREATE, so a database that
        // vanished meanwhile is an error rather than a new empty file.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(&source, flags)
            .with_context(|| format!("opening {}", source.display()))?;
        connection.busy_timeout(std::time::Duration::from_secs(30))?;
        let version = user_version(&connection)?;
        if version > SCHEMA {
            bail!(
                "{} has data schema version {version}, newer than {SCHEMA}, the newest this build writes",
                source.display()
            );
        }
        connection
            .execute("VACUUM INTO ?1", [copy_text])
            .with_context(|| format!("copying {}", source.display()))?;
    } else {
        let mut connection = Connection::open_in_memory()?;
        store::migrate(&mut connection)?;
        connection
            .execute("VACUUM INTO ?1", [copy_text])
            .context("writing an empty board")?;
    }

    let schema = {
        let connection = Connection::open_with_flags(
            &copy,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {}", copy.display()))?;
        let mode: String = connection.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("delete") {
            bail!("the copy stayed in journal mode {mode}");
        }
        if user_version(&connection)? >= FOLLOWING_SINCE {
            connection.execute(
                "UPDATE tracon_sync SET events_cursor=NULL,following=NULL,follow_error=NULL WHERE singleton=1",
                [],
            )?;
        }
        user_version(&connection)?
    };
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = out.join(format!("{DATABASE}{suffix}"));
        if sidecar.exists() {
            bail!("the copy left {} behind", sidecar.display());
        }
    }
    set_private(&copy)?;

    if config.jira_site.is_some() || config.jira_profile.is_some() {
        let mut table = toml::Table::new();
        if let Some(site) = &config.jira_site {
            table.insert(
                "jira_site".into(),
                site.as_str().trim_end_matches('/').into(),
            );
        }
        if let Some(profile) = &config.jira_profile {
            table.insert("jira_profile".into(), profile.clone().into());
        }
        let path = out.join("plugin.toml");
        std::fs::write(&path, toml::to_string(&table)?)
            .with_context(|| format!("writing {}", path.display()))?;
        set_private(&path)?;
    }

    let mut total = 0;
    for entry in std::fs::read_dir(out)? {
        total += entry?.metadata()?.len();
    }
    if total > MAX_BYTES {
        bail!(
            "the export is {total} bytes, over the {} MiB a Tracon snapshot holds",
            MAX_BYTES / (1024 * 1024)
        );
    }
    Ok(schema)
}

/// The board in `data` as the JSON Workboard's Worker imports
/// (`Store.importBoard` in `worker/src/store.ts`). The Worker knows nothing of
/// Jira, so what a task drew from its issue is written into the task: its
/// title, the project its key matched, and a link to the ticket. The change of
/// a linked Tracon item becomes a link too. Nothing in `data` changes, and
/// `serve` may keep running.
pub fn export_board(data: &Path) -> Result<Value> {
    if !data.join(DATABASE).is_file() {
        bail!("no {DATABASE} in {}", data.display());
    }
    let copy = std::env::temp_dir().join(format!("workboard-export-{}", uuid::Uuid::new_v4()));
    let mut private = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
    private
        .create(&copy)
        .with_context(|| format!("creating {}", copy.display()))?;
    let board = read_copy(data, &copy);
    // Removed whatever came of it: it is a copy of the whole board.
    let removed = std::fs::remove_dir_all(&copy);
    let board = board?;
    removed.with_context(|| format!("removing the copy in {}", copy.display()))?;

    let mut tasks = Vec::with_capacity(board.tasks.len());
    for task in board.tasks {
        let mut links: Vec<Value> = Vec::new();
        let mut add = |url: &str, label: Option<&str>| {
            if !links.iter().any(|l| l["url"] == url) {
                links.push(json!({ "url": url, "label": label }));
            }
        };
        if let Some(jira) = &task.jira {
            let url = jira.url.as_deref().with_context(|| {
                format!(
                    "the board has Jira issues but no Jira site to link them to; add jira_site to {}",
                    data.join("plugin.toml").display()
                )
            })?;
            add(url, Some(&jira.key));
        }
        for link in &task.links {
            add(&link.url, Some(&link.label));
        }
        if let Some(url) = task
            .tracon
            .as_ref()
            .and_then(|t| t.snapshot.change_url.as_deref())
        {
            add(url, None);
        }
        tasks.push(json!({
            "id": task.id, "title": task.title, "next_action": task.next_action,
            "notes": task.notes, "state": task.state, "today": task.today,
            "waiting_for": task.waiting_for, "review_on": task.review_on, "links": links,
            "tags": task.tags, "project_id": task.effective_project_id, "version": task.version,
            "created_at": task.created_at, "updated_at": task.updated_at,
        }));
    }
    let projects: Vec<Value> = board
        .projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id, "name": p.name, "position": p.position, "target_on": p.target_on,
                "repo_remote": p.repo_remote, "version": p.version, "created_at": p.created_at,
                "updated_at": p.updated_at,
            })
        })
        .collect();
    Ok(json!({ "format": "workboard-board-1", "projects": projects, "tasks": tasks }))
}

/// The board in `data`, read from a copy of it in `copy`.
fn read_copy(data: &Path, copy: &Path) -> Result<Board> {
    export(data, copy)?;
    let config = PluginConfig::load(&copy.join("plugin.toml"))?;
    let store = store::Store::open_read_only(copy, config.jira_site.as_ref())?;
    store.board(chrono::Local::now().date_naive().to_string(), false)
}

fn user_version(connection: &Connection) -> Result<u32> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    u32::try_from(version).context("the database's user_version is negative")
}

fn set_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| path.display().to_string())
}
