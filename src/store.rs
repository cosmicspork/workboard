use crate::model::{
    AssignProject, Board, CreateProject, CreateTask, Identity, JiraFact, Link, ParentIssue,
    Project, Snapshot, SourceIssue, Sync, Task, TraconLink, TraconSync, TriageInput, UpdateProject,
    UpdateTask,
};
use anyhow::{Context, anyhow};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use url::Url;
use uuid::Uuid;

pub struct Store {
    connection: Mutex<Connection>,
    /// The configured Jira site; browse links and refreshes need it, the rest
    /// of the board does not.
    site: Option<Url>,
    /// Started by a Tracon node with its socket, so the board can start,
    /// link and refresh Tracon work items.
    tracon: bool,
    /// Counts changes to linked items' snapshots and links in this process,
    /// so an open page can tell cheaply that it should reload.
    changes: std::sync::atomic::AtomicU64,
    /// A read copy of data another Tracon node owns: opened so that nothing
    /// can be written, and every write is refused before it reaches here.
    read_only: bool,
}

#[derive(Debug)]
pub enum StoreError {
    Invalid(String),
    IdentityChanged,
    NotFound,
    Conflict,
    Internal(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "{message}"),
            Self::IdentityChanged => {
                f.write_str("Jira account differs from the account bound to this workboard")
            }
            Self::NotFound => f.write_str("not found"),
            Self::Conflict => f.write_str("record was changed by another request"),
            Self::Internal(message) => write!(f, "{message}"),
        }
    }
}
impl std::error::Error for StoreError {}

const MAX_TAGS: usize = 20;
const MAX_PROJECT_KEYS: usize = 50;

const TASK_SELECT: &str = "SELECT t.id,t.jira_issue_id,t.title_override,t.next_action,t.notes,t.state,t.today,t.waiting_for,t.review_on,t.links_json,t.created_at,t.updated_at,t.version,j.id,j.key,j.summary,j.status_name,j.status_category,j.priority,j.issue_type,j.last_seen_at,j.present_in_latest,t.project_id,j.labels_json,j.parent_key,j.parent_summary,j.parent_type,t.tracon_work_id,t.tracon_created,t.tracon_title,t.tracon_state,t.tracon_change_state,t.tracon_change_url,t.tracon_holder,t.tracon_phase,t.tracon_synced_at FROM tasks t LEFT JOIN jira_issues j ON j.id=t.jira_issue_id";

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE jira_issues(id TEXT PRIMARY KEY,key TEXT NOT NULL,summary TEXT NOT NULL,status_name TEXT NOT NULL,status_category TEXT NOT NULL CHECK(status_category IN ('new','indeterminate','done')),priority TEXT,issue_type TEXT,last_seen_at TEXT NOT NULL,present_in_latest INTEGER NOT NULL CHECK(present_in_latest IN (0,1))); CREATE TABLE tasks(id TEXT PRIMARY KEY,jira_issue_id TEXT UNIQUE REFERENCES jira_issues(id),title_override TEXT,next_action TEXT NOT NULL DEFAULT '',notes TEXT NOT NULL DEFAULT '',state TEXT NOT NULL CHECK(state IN ('inbox','next','waiting','later','done')),today INTEGER NOT NULL DEFAULT 0 CHECK(today IN (0,1)),waiting_for TEXT,review_on TEXT,links_json TEXT NOT NULL DEFAULT '[]',created_at TEXT NOT NULL,updated_at TEXT NOT NULL,version INTEGER NOT NULL DEFAULT 1 CHECK(version>0),CHECK(today=0 OR state='next'),CHECK(jira_issue_id IS NOT NULL OR (title_override IS NOT NULL AND length(trim(title_override))>0))); CREATE TABLE jira_sync(singleton INTEGER PRIMARY KEY CHECK(singleton=1),site TEXT,account_email TEXT,last_attempt_at TEXT,last_success_at TEXT,error_code TEXT,issue_count INTEGER NOT NULL DEFAULT 0,open_count INTEGER NOT NULL DEFAULT 0,done_count INTEGER NOT NULL DEFAULT 0); INSERT INTO jira_sync(singleton) VALUES(1);",
    "ALTER TABLE jira_issues ADD COLUMN labels_json TEXT NOT NULL DEFAULT '[]'; ALTER TABLE jira_issues ADD COLUMN parent_key TEXT; ALTER TABLE jira_issues ADD COLUMN parent_summary TEXT; ALTER TABLE jira_issues ADD COLUMN parent_type TEXT; CREATE TABLE projects(id TEXT PRIMARY KEY,name TEXT NOT NULL UNIQUE COLLATE NOCASE,position INTEGER NOT NULL UNIQUE,target_on TEXT,jira_keys_json TEXT NOT NULL DEFAULT '[]',created_at TEXT NOT NULL,updated_at TEXT NOT NULL,version INTEGER NOT NULL DEFAULT 1 CHECK(version>0)); ALTER TABLE tasks ADD COLUMN project_id TEXT REFERENCES projects(id); CREATE TABLE task_tags(task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,tag TEXT NOT NULL,PRIMARY KEY(task_id,tag)); CREATE INDEX task_tags_tag ON task_tags(tag);",
    "ALTER TABLE tasks ADD COLUMN tracon_work_id TEXT; CREATE UNIQUE INDEX tasks_tracon_work_id ON tasks(tracon_work_id) WHERE tracon_work_id IS NOT NULL; ALTER TABLE tasks ADD COLUMN tracon_created INTEGER NOT NULL DEFAULT 0 CHECK(tracon_created IN (0,1)); ALTER TABLE tasks ADD COLUMN tracon_title TEXT; ALTER TABLE tasks ADD COLUMN tracon_state TEXT; ALTER TABLE tasks ADD COLUMN tracon_change_state TEXT; ALTER TABLE tasks ADD COLUMN tracon_change_url TEXT; ALTER TABLE tasks ADD COLUMN tracon_holder TEXT; ALTER TABLE tasks ADD COLUMN tracon_phase TEXT; ALTER TABLE tasks ADD COLUMN tracon_synced_at TEXT; ALTER TABLE projects ADD COLUMN repo_remote TEXT; CREATE TABLE tracon_sync(singleton INTEGER PRIMARY KEY CHECK(singleton=1),last_attempt_at TEXT,last_success_at TEXT,error_code TEXT,error_message TEXT); INSERT INTO tracon_sync(singleton) VALUES(1);",
    "ALTER TABLE tracon_sync ADD COLUMN events_cursor TEXT; ALTER TABLE tracon_sync ADD COLUMN following TEXT; ALTER TABLE tracon_sync ADD COLUMN follow_error TEXT;",
];

/// The data schema version this build writes and the newest it reads: the
/// database's `user_version` once every migration has run. `export` prints
/// it, and `tracon-plugin.toml` declares it as `data_schema`.
pub const SCHEMA: u32 = MIGRATIONS.len() as u32;

/// The database's file name in a data directory.
pub const DATABASE: &str = "workboard.sqlite3";

thread_local! {
    /// When the write running on this thread was made, if not now: see
    /// [`as_of`].
    static AS_OF: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// Run `job`, whose writes record `called_ms` (Unix milliseconds) as the
/// time they were made instead of now. A write another Tracon node queued
/// for this one, the owner of the data, is applied when it arrives, but
/// was made when it was called there; its tasks and projects say so. A
/// time later than now is taken as now. Store writes run synchronously on
/// the calling thread, so a thread-local scope reaches each of them.
pub fn as_of<T>(called_ms: Option<i64>, job: impl FnOnce() -> T) -> T {
    struct Reset(Option<i64>);
    impl Drop for Reset {
        fn drop(&mut self) {
            AS_OF.with(|at| at.set(self.0));
        }
    }
    let _reset = Reset(AS_OF.with(|at| at.replace(called_ms)));
    job()
}

impl Store {
    pub fn init(dir: &Path, site: &Url) -> anyhow::Result<Self> {
        Self::open(dir, Some(site))
    }

    /// Open the board in `dir`, with or without a configured Jira site.
    pub fn open(dir: &Path, site: Option<&Url>) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("creating data directory {}", dir.display()))?;
        set_mode(dir, 0o700)?;
        let path = dir.join(DATABASE);
        let mut connection = Connection::open(&path).context("opening workboard database")?;
        set_mode(&path, 0o600)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        migrate(&mut connection)?;
        // SQLite creates sidecars lazily. Restrict existing sidecars whenever the store opens.
        for suffix in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{}", path.display(), suffix));
            if sidecar.exists() {
                set_mode(&sidecar, 0o600)?;
            }
        }
        Ok(Self::with_connection(connection, site, false))
    }

    /// Open the read copy in `dir` that a Tracon node keeps of data another
    /// node owns, without writing anything there: no directory, mode, journal
    /// or migration. The node unpacks each snapshot into a directory of its
    /// own and starts the plugin afresh on a newer one, so the file never
    /// changes under this process; `immutable` lets SQLite take no locks and
    /// create no journal, WAL or SHM file. A copy of an older schema is
    /// migrated in memory; one of a newer schema is refused. The connection
    /// is `query_only`, so SQLite itself refuses a write that got this far.
    pub fn open_read_only(dir: &Path, site: Option<&Url>) -> anyhow::Result<Self> {
        let path = dir.join(DATABASE);
        if !path.is_file() {
            anyhow::bail!(
                "no read copy: {} is missing; a Tracon node starts --read-only on a snapshot holding it",
                path.display()
            );
        }
        let absolute =
            std::fs::canonicalize(&path).with_context(|| format!("reading {}", path.display()))?;
        let mut uri = Url::from_file_path(&absolute)
            .map_err(|()| anyhow!("{} is not an absolute path", absolute.display()))?;
        uri.set_query(Some("mode=ro&immutable=1"));
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_URI
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let copy = Connection::open_with_flags(uri.as_str(), flags)
            .with_context(|| format!("opening the read copy {}", path.display()))?;
        let version: i64 = copy
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .with_context(|| format!("reading the read copy {}", path.display()))?;
        let connection = match version.cmp(&(SCHEMA as i64)) {
            std::cmp::Ordering::Greater => anyhow::bail!(
                "the read copy's data schema version {version} is newer than {SCHEMA}, the newest this build reads; update Workboard"
            ),
            std::cmp::Ordering::Equal => copy,
            std::cmp::Ordering::Less => {
                let mut memory = Connection::open_in_memory()?;
                rusqlite::backup::Backup::new(&copy, &mut memory)?.run_to_completion(
                    256,
                    std::time::Duration::ZERO,
                    None,
                )?;
                drop(copy);
                migrate(&mut memory)?;
                memory
            }
        };
        connection.pragma_update(None, "query_only", "ON")?;
        Ok(Self::with_connection(connection, site, true))
    }

    fn with_connection(connection: Connection, site: Option<&Url>, read_only: bool) -> Self {
        Self {
            connection: Mutex::new(connection),
            site: site.cloned(),
            tracon: false,
            changes: std::sync::atomic::AtomicU64::new(0),
            read_only,
        }
    }

    /// A read copy of data another node owns: every write is refused.
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// This board in plugin mode with the node's socket: the Tracon controls
    /// show and the Tracon routes work.
    pub fn with_tracon(mut self, available: bool) -> Self {
        self.tracon = available;
        self
    }

    pub fn tracon_available(&self) -> bool {
        self.tracon
    }

    /// How many times a linked item's snapshot or a link changed since this
    /// process started.
    pub fn tracon_changes(&self) -> u64 {
        self.changes.load(std::sync::atomic::Ordering::Acquire)
    }

    fn changed(&self) {
        self.changes
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    /// The board's Tracon status alone, without the board.
    pub fn tracon_sync(&self) -> Result<TraconSync, StoreError> {
        let connection = self.lock()?;
        read_tracon_sync(&connection, self.tracon).map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// The `events/subscribe` cursor to carry on from, if any.
    pub fn events_cursor(&self) -> Result<Option<String>, StoreError> {
        let connection = self.lock()?;
        connection
            .query_row(
                "SELECT events_cursor FROM tracon_sync WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .map_err(internal)
    }

    pub fn set_events_cursor(&self, cursor: Option<&str>) -> Result<(), StoreError> {
        let connection = self.lock()?;
        connection
            .execute(
                "UPDATE tracon_sync SET events_cursor=?1 WHERE singleton=1",
                [cursor],
            )
            .map_err(internal)?;
        Ok(())
    }

    /// How following Tracon's events goes: `live`, `retrying` (with why),
    /// or `unsupported` (the node refused the method; refreshes stand in).
    pub fn set_following(&self, state: &str, error: Option<&str>) -> Result<(), StoreError> {
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE tracon_sync SET following=?1,follow_error=?2 WHERE singleton=1 AND (following IS NOT ?1 OR follow_error IS NOT ?2)",
                params![state, error],
            )
            .map_err(internal)?;
        drop(connection);
        if changed > 0 {
            self.changed();
        }
        Ok(())
    }

    /// Following is live: events bring the items this plugin created.
    pub fn following_live(&self) -> bool {
        self.lock()
            .ok()
            .and_then(|c| {
                c.query_row(
                    "SELECT following FROM tracon_sync WHERE singleton=1",
                    [],
                    |r| r.get::<_, Option<String>>(0),
                )
                .ok()
            })
            .flatten()
            .as_deref()
            == Some("live")
    }

    pub fn board(&self, local_date: String, refresh_in_progress: bool) -> anyhow::Result<Board> {
        validate_date(&local_date).map_err(|e| anyhow!(e))?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))?;
        let mut statement =
            connection.prepare(&format!("{TASK_SELECT} ORDER BY t.created_at,t.id"))?;
        let mut tasks = statement
            .query_map([], |row| task_from_row(row, self.site.as_ref()))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let projects = read_projects(&connection)?;
        hydrate(&connection, &mut tasks, &projects)?;
        let sync = read_sync(&connection, refresh_in_progress)?;
        let tracon = read_tracon_sync(&connection, self.tracon)?;
        Ok(Board {
            local_date,
            projects,
            tasks,
            sync,
            tracon,
            read_only: self.read_only,
        })
    }

    pub fn sync(&self) -> anyhow::Result<Sync> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))?;
        read_sync(&connection, false)
    }

    pub fn create(&self, input: CreateTask) -> Result<Task, StoreError> {
        validate_create(&input)?;
        let tags = normalize_tags(&input.tags)?;
        let id = Uuid::new_v4().to_string();
        let now = now_utc();
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        require_project(&transaction, input.project_id.as_deref())?;
        let links =
            serde_json::to_string(&input.links).map_err(|e| StoreError::Internal(e.to_string()))?;
        transaction.execute("INSERT INTO tasks(id,title_override,next_action,notes,state,today,links_json,created_at,updated_at,project_id) VALUES(?1,?2,?3,?4,'inbox',0,?5,?6,?6,?7)", params![id,input.title,input.next_action,input.notes,links,now,input.project_id]).map_err(internal)?;
        write_tags(&transaction, &id, &tags)?;
        let task = load_task(&transaction, &id, self.site.as_ref())?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        Ok(task)
    }

    pub fn task(&self, id: &str) -> Result<Task, StoreError> {
        let connection = self.lock()?;
        load_task(&connection, id, self.site.as_ref())?.ok_or(StoreError::NotFound)
    }

    pub fn update(&self, id: &str, input: UpdateTask) -> Result<Task, StoreError> {
        validate_update(&input)?;
        let tags = normalize_tags(&input.tags)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let existing = task_local(&transaction, id)
            .map_err(internal)?
            .ok_or(StoreError::NotFound)?;
        if existing.0 != input.version {
            return Err(StoreError::Conflict);
        }
        if existing.1.is_none()
            && input
                .title_override
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(StoreError::Invalid("manual task title is required".into()));
        }
        require_project(&transaction, input.project_id.as_deref())?;
        let now = now_utc();
        let links =
            serde_json::to_string(&input.links).map_err(|e| StoreError::Internal(e.to_string()))?;
        let changed = transaction.execute("UPDATE tasks SET title_override=?1,next_action=?2,notes=?3,state=?4,today=?5,waiting_for=?6,review_on=?7,links_json=?8,updated_at=?9,project_id=?10,version=version+1 WHERE id=?11 AND version=?12", params![input.title_override,input.next_action,input.notes,input.state,input.today as i64,input.waiting_for,input.review_on,links,now,input.project_id,id,input.version]).map_err(internal)?;
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        write_tags(&transaction, id, &tags)?;
        let task = load_task(&transaction, id, self.site.as_ref())?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        Ok(task)
    }

    pub fn triage(&self, input: TriageInput) -> Result<Vec<Task>, StoreError> {
        if !["next", "later", "done"].contains(&input.state.as_str()) {
            return Err(StoreError::Invalid(
                "triage state must be next, later, or done".into(),
            ));
        }
        validate_optional_date(input.review_on.as_deref())?;
        validate_selection(&input.items)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        check_versions(&transaction, &input.items)?;
        let now = now_utc();
        for item in &input.items {
            transaction.execute("UPDATE tasks SET state=?1,today=CASE WHEN ?1='next' THEN today ELSE 0 END,review_on=?2,updated_at=?3,version=version+1 WHERE id=?4 AND version=?5", params![input.state,input.review_on,now,item.id,item.version]).map_err(internal)?;
        }
        let tasks = load_tasks(&transaction, &input.items, self.site.as_ref())?;
        transaction.commit().map_err(internal)?;
        Ok(tasks)
    }

    pub fn assign_project(&self, input: AssignProject) -> Result<Vec<Task>, StoreError> {
        validate_selection(&input.items)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        require_project(&transaction, input.project_id.as_deref())?;
        check_versions(&transaction, &input.items)?;
        let now = now_utc();
        for item in &input.items {
            transaction.execute("UPDATE tasks SET project_id=?1,updated_at=?2,version=version+1 WHERE id=?3 AND version=?4", params![input.project_id,now,item.id,item.version]).map_err(internal)?;
        }
        let tasks = load_tasks(&transaction, &input.items, self.site.as_ref())?;
        transaction.commit().map_err(internal)?;
        Ok(tasks)
    }

    pub fn projects(&self) -> Result<Vec<Project>, StoreError> {
        let connection = self.lock()?;
        read_projects(&connection).map_err(internal)
    }

    pub fn create_project(&self, input: CreateProject) -> Result<Project, StoreError> {
        let name = validate_project_name(&input.name)?;
        validate_optional_date(input.target_on.as_deref())?;
        let keys = normalize_jira_keys(&input.jira_keys)?;
        let id = Uuid::new_v4().to_string();
        let now = now_utc();
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        check_project_conflicts(&transaction, None, &name, &keys)?;
        let position: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(position),0)+1 FROM projects",
                [],
                |r| r.get(0),
            )
            .map_err(internal)?;
        let keys_json = to_json(&keys)?;
        transaction.execute("INSERT INTO projects(id,name,position,target_on,jira_keys_json,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)", params![id,name,position,input.target_on,keys_json,now]).map_err(internal)?;
        let project = load_project(&transaction, &id)?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        Ok(project)
    }

    pub fn update_project(&self, id: &str, input: UpdateProject) -> Result<Project, StoreError> {
        let name = validate_project_name(&input.name)?;
        validate_optional_date(input.target_on.as_deref())?;
        let keys = normalize_jira_keys(&input.jira_keys)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let current = load_project(&transaction, id)?.ok_or(StoreError::NotFound)?;
        if current.version != input.version {
            return Err(StoreError::Conflict);
        }
        check_project_conflicts(&transaction, Some(id), &name, &keys)?;
        let keys_json = to_json(&keys)?;
        transaction.execute("UPDATE projects SET name=?1,target_on=?2,jira_keys_json=?3,updated_at=?4,version=version+1 WHERE id=?5 AND version=?6", params![name,input.target_on,keys_json,now_utc(),id,input.version]).map_err(internal)?;
        let project = load_project(&transaction, id)?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        Ok(project)
    }

    pub fn order_projects(&self, ids: &[String]) -> Result<Vec<Project>, StoreError> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let existing: HashSet<String> = read_projects(&transaction)
            .map_err(internal)?
            .into_iter()
            .map(|p| p.id)
            .collect();
        let requested: HashSet<&String> = ids.iter().collect();
        if requested.len() != ids.len()
            || ids.len() != existing.len()
            || ids.iter().any(|id| !existing.contains(id))
        {
            return Err(StoreError::Invalid(
                "project order must list every project exactly once".into(),
            ));
        }
        // Positions are unique, so move them out of the way before assigning the new order.
        transaction
            .execute("UPDATE projects SET position=-position", [])
            .map_err(internal)?;
        let now = now_utc();
        for (index, id) in ids.iter().enumerate() {
            transaction
                .execute(
                    "UPDATE projects SET position=?1,updated_at=?2 WHERE id=?3",
                    params![index as i64 + 1, now, id],
                )
                .map_err(internal)?;
        }
        let projects = read_projects(&transaction).map_err(internal)?;
        transaction.commit().map_err(internal)?;
        Ok(projects)
    }

    pub fn delete_project(&self, id: &str, version: i64) -> Result<(), StoreError> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let current = load_project(&transaction, id)?.ok_or(StoreError::NotFound)?;
        if current.version != version {
            return Err(StoreError::Conflict);
        }
        transaction
            .execute(
                "UPDATE tasks SET project_id=NULL,updated_at=?1,version=version+1 WHERE project_id=?2",
                params![now_utc(), id],
            )
            .map_err(internal)?;
        transaction
            .execute("DELETE FROM projects WHERE id=?1", [id])
            .map_err(internal)?;
        transaction.commit().map_err(internal)?;
        Ok(())
    }

    pub fn apply_refresh(
        &self,
        identity: &Identity,
        issues: &[SourceIssue],
        now: &str,
    ) -> Result<Sync, StoreError> {
        validate_nonempty(now, "refresh timestamp")?;
        validate_nonempty(&identity.site, "Jira site identity")?;
        validate_nonempty(&identity.account_email, "Jira account email")?;
        let Some(site) = self.site.as_ref() else {
            return Err(StoreError::Invalid("No Jira site is configured.".into()));
        };
        let configured_host = site.host_str().unwrap_or_default();
        if !identity.site.eq_ignore_ascii_case(configured_host) {
            return Err(StoreError::IdentityChanged);
        }
        validate_sources(issues)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let bound: (Option<String>, Option<String>) = transaction
            .query_row(
                "SELECT site,account_email FROM jira_sync WHERE singleton=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(internal)?;
        if bound
            .0
            .as_deref()
            .is_some_and(|site| !site.eq_ignore_ascii_case(&identity.site))
            || bound
                .1
                .as_deref()
                .is_some_and(|email| !email.eq_ignore_ascii_case(&identity.account_email))
        {
            return Err(StoreError::IdentityChanged);
        }
        transaction
            .execute("UPDATE jira_issues SET present_in_latest=0", [])
            .map_err(internal)?;
        for issue in issues {
            let labels = to_json(&issue.labels)?;
            let parent = issue.parent.as_ref();
            transaction.execute("INSERT INTO jira_issues(id,key,summary,status_name,status_category,priority,issue_type,last_seen_at,present_in_latest,labels_json,parent_key,parent_summary,parent_type) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET key=excluded.key,summary=excluded.summary,status_name=excluded.status_name,status_category=excluded.status_category,priority=excluded.priority,issue_type=excluded.issue_type,last_seen_at=excluded.last_seen_at,present_in_latest=1,labels_json=excluded.labels_json,parent_key=excluded.parent_key,parent_summary=excluded.parent_summary,parent_type=excluded.parent_type", params![issue.id,issue.key,issue.summary,issue.status_name,issue.status_category,issue.priority,issue.issue_type,now,labels,parent.map(|p| &p.key),parent.and_then(|p| p.summary.as_ref()),parent.and_then(|p| p.issue_type.as_ref())]).map_err(internal)?;
            if issue.status_category != "done" {
                transaction.execute("INSERT INTO tasks(id,jira_issue_id,next_action,notes,state,today,links_json,created_at,updated_at) SELECT ?1,?2,'','','inbox',0,'[]',?3,?3 WHERE NOT EXISTS(SELECT 1 FROM tasks WHERE jira_issue_id=?2)", params![Uuid::new_v4().to_string(),issue.id,now]).map_err(internal)?;
            }
        }
        let open_count = issues
            .iter()
            .filter(|i| i.status_category != "done")
            .count() as i64;
        let done_count = issues.len() as i64 - open_count;
        transaction.execute("UPDATE jira_sync SET site=?1,account_email=?2,last_attempt_at=?3,last_success_at=?3,error_code=NULL,issue_count=?4,open_count=?5,done_count=?6 WHERE singleton=1", params![identity.site,identity.account_email,now,issues.len() as i64,open_count,done_count]).map_err(internal)?;
        let sync =
            read_sync(&transaction, false).map_err(|e| StoreError::Internal(e.to_string()))?;
        transaction.commit().map_err(internal)?;
        Ok(sync)
    }

    pub fn record_failure(&self, now: &str, error_code: &str) -> anyhow::Result<Sync> {
        if now.trim().is_empty() || error_code.trim().is_empty() {
            return Err(anyhow!("timestamp and error code are required"));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| anyhow!("database lock poisoned"))?;
        connection.execute(
            "UPDATE jira_sync SET last_attempt_at=?1,error_code=?2 WHERE singleton=1",
            params![now, error_code],
        )?;
        read_sync(&connection, false)
    }

    /// Link task `id` to Tracon work item `work_id` with its first
    /// snapshot. Refused when the task already has an item or the item is
    /// linked to another task. Linking changes no field of the task's own,
    /// so its version stays as it is.
    pub fn link_tracon(
        &self,
        id: &str,
        work_id: &str,
        created: bool,
        snapshot: &Snapshot,
        now: &str,
    ) -> Result<Task, StoreError> {
        validate_work_id(work_id)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let current: Option<Option<String>> = transaction
            .query_row("SELECT tracon_work_id FROM tasks WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(internal)?;
        match current {
            None => return Err(StoreError::NotFound),
            Some(Some(linked)) => {
                return Err(StoreError::Invalid(format!(
                    "This task is already linked to Tracon work item {linked}."
                )));
            }
            Some(None) => {}
        }
        let other: Option<String> = transaction
            .query_row(
                "SELECT id FROM tasks WHERE tracon_work_id=?1",
                [work_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(internal)?;
        if let Some(other) = other {
            return Err(StoreError::Invalid(format!(
                "Tracon work item {work_id} is already linked to task {other}."
            )));
        }
        transaction
            .execute(
                "UPDATE tasks SET tracon_work_id=?1,tracon_created=?2 WHERE id=?3",
                params![work_id, created as i64, id],
            )
            .map_err(internal)?;
        write_snapshot(&transaction, work_id, snapshot, now)?;
        let task = load_task(&transaction, id, self.site.as_ref())?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        self.changed();
        Ok(task)
    }

    /// Clear task `id`'s link to `work_id`. Only Workboard's columns change;
    /// the Tracon item is left alone. A task linked to another item, or to
    /// none, is refused as changed.
    pub fn unlink_tracon(&self, id: &str, work_id: &str) -> Result<Task, StoreError> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let current: Option<Option<String>> = transaction
            .query_row("SELECT tracon_work_id FROM tasks WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(internal)?;
        match current {
            None => return Err(StoreError::NotFound),
            Some(linked) if linked.as_deref() != Some(work_id) => {
                return Err(StoreError::Conflict);
            }
            Some(_) => {}
        }
        transaction
            .execute(
                "UPDATE tasks SET tracon_work_id=NULL,tracon_created=0,tracon_title=NULL,tracon_state=NULL,tracon_change_state=NULL,tracon_change_url=NULL,tracon_holder=NULL,tracon_phase=NULL,tracon_synced_at=NULL WHERE id=?1",
                [id],
            )
            .map_err(internal)?;
        let task = load_task(&transaction, id, self.site.as_ref())?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        self.changed();
        Ok(task)
    }

    /// Every linked item: its work id, its task, and whether this plugin
    /// created it.
    pub fn tracon_links(&self) -> Result<Vec<(String, String, bool)>, StoreError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare("SELECT tracon_work_id,id,tracon_created FROM tasks WHERE tracon_work_id IS NOT NULL ORDER BY id")
            .map_err(internal)?;
        statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)))
            .map_err(internal)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(internal)
    }

    /// Replace the snapshot of the task linked to `work_id`; `false` when no
    /// task is. A snapshot is Tracon's, so the task's version stays.
    pub fn update_snapshot(
        &self,
        work_id: &str,
        snapshot: &Snapshot,
        now: &str,
    ) -> Result<bool, StoreError> {
        let connection = self.lock()?;
        let before = snapshot_row(&connection, work_id)?;
        let written = write_snapshot(&connection, work_id, snapshot, now)?;
        drop(connection);
        if written && before.as_ref() != Some(snapshot) {
            self.changed();
        }
        Ok(written)
    }

    /// The snapshot the task linked to `work_id` holds.
    pub fn snapshot_of(&self, work_id: &str) -> Result<Snapshot, StoreError> {
        let connection = self.lock()?;
        snapshot_row(&connection, work_id)?.ok_or(StoreError::NotFound)
    }

    /// The task linked to `work_id`, if any.
    pub fn task_of_work(&self, work_id: &str) -> Result<Option<String>, StoreError> {
        let connection = self.lock()?;
        connection
            .query_row(
                "SELECT id FROM tasks WHERE tracon_work_id=?1",
                [work_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(internal)
    }

    /// The outcome of a Tracon refresh: `error` is `(code, message)` when it
    /// failed.
    pub fn record_tracon_sync(
        &self,
        now: &str,
        error: Option<(&str, &str)>,
    ) -> Result<TraconSync, StoreError> {
        let connection = self.lock()?;
        match error {
            None => connection.execute(
                "UPDATE tracon_sync SET last_attempt_at=?1,last_success_at=?1,error_code=NULL,error_message=NULL WHERE singleton=1",
                [now],
            ),
            Some((code, message)) => connection.execute(
                "UPDATE tracon_sync SET last_attempt_at=?1,error_code=?2,error_message=?3 WHERE singleton=1",
                params![now, code, message],
            ),
        }
        .map_err(internal)?;
        read_tracon_sync(&connection, self.tracon).map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// Set or clear project `id`'s repository, the default for "Start in
    /// Tracon".
    pub fn set_project_repo(
        &self,
        id: &str,
        version: i64,
        repo_remote: Option<&str>,
    ) -> Result<Project, StoreError> {
        let repo = repo_remote.map(validate_repo_remote).transpose()?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(internal)?;
        let current = load_project(&transaction, id)?.ok_or(StoreError::NotFound)?;
        if current.version != version {
            return Err(StoreError::Conflict);
        }
        transaction
            .execute(
                "UPDATE projects SET repo_remote=?1,updated_at=?2,version=version+1 WHERE id=?3 AND version=?4",
                params![repo, now_utc(), id, version],
            )
            .map_err(internal)?;
        let project = load_project(&transaction, id)?.ok_or(StoreError::NotFound)?;
        transaction.commit().map_err(internal)?;
        Ok(project)
    }

    /// Refuse a project `name` or Jira `keys` another project already has,
    /// as creating or updating project `id` would. Writes nothing.
    pub fn check_project(
        &self,
        id: Option<&str>,
        name: &str,
        keys: &[String],
    ) -> Result<(), StoreError> {
        let connection = self.lock()?;
        check_project_conflicts(&connection, id, name, keys)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.connection
            .lock()
            .map_err(|_| StoreError::Internal("database lock poisoned".into()))
    }
}

fn set_mode(path: &Path, mode: u32) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}
/// Bring `connection` to [`SCHEMA`], refusing a newer one.
pub(crate) fn migrate(connection: &mut Connection) -> anyhow::Result<()> {
    let supported = MIGRATIONS.len() as i64;
    let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > supported {
        return Err(anyhow!(
            "database schema version {version} is newer than supported version {supported}"
        ));
    }
    for (index, step) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = connection.transaction()?;
        tx.execute_batch(step)
            .with_context(|| format!("applying schema version {}", index + 1))?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
fn validate_nonempty(s: &str, name: &str) -> Result<(), StoreError> {
    if s.trim().is_empty() {
        Err(StoreError::Invalid(format!("{name} must not be empty")))
    } else {
        Ok(())
    }
}
/// The text "null" in a nullable field is almost always a client that coerced
/// null to a string, not a value anyone meant to keep.
fn validate_not_null_text(s: &str, name: &str) -> Result<(), StoreError> {
    if s.trim().eq_ignore_ascii_case("null") {
        Err(StoreError::Invalid(format!(
            "{name} must not be the text \"null\"; send null to clear it"
        )))
    } else {
        Ok(())
    }
}
fn validate_date(date: &str) -> Result<(), StoreError> {
    if date.len() != 10 || NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
        return Err(StoreError::Invalid(
            "date must be a valid YYYY-MM-DD calendar date".into(),
        ));
    }
    Ok(())
}
pub(crate) fn validate_optional_date(date: Option<&str>) -> Result<(), StoreError> {
    if let Some(date) = date {
        validate_date(date)?;
    }
    Ok(())
}
fn validate_text(s: &str, field: &str, max: usize) -> Result<(), StoreError> {
    if s.chars().count() > max {
        return Err(StoreError::Invalid(format!(
            "{field} exceeds {max} characters"
        )));
    }
    Ok(())
}
fn validate_links(links: &[Link]) -> Result<(), StoreError> {
    if links.len() > 20 {
        return Err(StoreError::Invalid("at most 20 links are allowed".into()));
    }
    for link in links {
        if link.label.trim().is_empty() {
            return Err(StoreError::Invalid("link label must not be empty".into()));
        }
        validate_text(&link.url, "link URL", 2048)?;
        let url = Url::parse(&link.url)
            .map_err(|_| StoreError::Invalid("link URL must be absolute HTTP or HTTPS".into()))?;
        if !["http", "https"].contains(&url.scheme())
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(StoreError::Invalid(
                "link URL must be HTTP or HTTPS without credentials".into(),
            ));
        }
    }
    Ok(())
}
pub(crate) fn validate_create(input: &CreateTask) -> Result<(), StoreError> {
    validate_nonempty(&input.title, "title")?;
    validate_text(&input.title, "title", 500)?;
    validate_text(&input.next_action, "next action", 16 * 1024)?;
    validate_text(&input.notes, "notes", 16 * 1024)?;
    validate_links(&input.links)
}
pub(crate) fn validate_update(input: &UpdateTask) -> Result<(), StoreError> {
    if input.version < 1 {
        return Err(StoreError::Invalid("version must be positive".into()));
    }
    if !["inbox", "next", "waiting", "later", "done"].contains(&input.state.as_str()) {
        return Err(StoreError::Invalid("invalid task state".into()));
    }
    if input.today && input.state != "next" {
        return Err(StoreError::Invalid(
            "Today is only valid for Next tasks".into(),
        ));
    }
    if let Some(title) = input.title_override.as_deref() {
        validate_nonempty(title, "title")?;
        validate_not_null_text(title, "title")?;
        validate_text(title, "title", 500)?;
    }
    validate_text(&input.next_action, "next action", 16 * 1024)?;
    validate_text(&input.notes, "notes", 16 * 1024)?;
    if let Some(waiting) = input.waiting_for.as_deref() {
        validate_not_null_text(waiting, "waiting for")?;
        validate_text(waiting, "waiting for", 500)?;
    }
    validate_optional_date(input.review_on.as_deref())?;
    validate_links(&input.links)
}
pub(crate) fn validate_selection(items: &[crate::model::VersionedId]) -> Result<(), StoreError> {
    if items.len() > 200 {
        return Err(StoreError::Invalid(
            "at most 200 tasks may be changed at once".into(),
        ));
    }
    let mut ids = HashSet::new();
    if items.iter().any(|item| !ids.insert(&item.id)) {
        return Err(StoreError::Invalid("duplicate task in selection".into()));
    }
    Ok(())
}
fn check_versions(
    connection: &Connection,
    items: &[crate::model::VersionedId],
) -> Result<(), StoreError> {
    for item in items {
        let version: Option<i64> = connection
            .query_row("SELECT version FROM tasks WHERE id=?1", [&item.id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(internal)?;
        match version {
            None => return Err(StoreError::NotFound),
            Some(version) if version != item.version => return Err(StoreError::Conflict),
            _ => {}
        }
    }
    Ok(())
}
fn validate_sources(issues: &[SourceIssue]) -> Result<(), StoreError> {
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    for issue in issues {
        for (field, value) in [
            ("id", &issue.id),
            ("key", &issue.key),
            ("summary", &issue.summary),
            ("status name", &issue.status_name),
            ("status category", &issue.status_category),
        ] {
            validate_nonempty(value, field)?;
        }
        if !["new", "indeterminate", "done"].contains(&issue.status_category.as_str()) {
            return Err(StoreError::Invalid(
                "unsupported Jira status category".into(),
            ));
        }
        if !ids.insert(&issue.id) || !keys.insert(&issue.key) {
            return Err(StoreError::Invalid("duplicate Jira issue ID or key".into()));
        }
        if issue.labels.len() > 100 || issue.labels.iter().any(|l| l.trim().is_empty()) {
            return Err(StoreError::Invalid("invalid Jira labels".into()));
        }
        if let Some(parent) = &issue.parent {
            validate_nonempty(&parent.key, "parent key")?;
        }
    }
    Ok(())
}
pub(crate) fn validate_project_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    validate_nonempty(name, "project name")?;
    validate_text(name, "project name", 200)?;
    Ok(name.to_owned())
}
pub(crate) fn normalize_jira_keys(keys: &[String]) -> Result<Vec<String>, StoreError> {
    if keys.len() > MAX_PROJECT_KEYS {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_PROJECT_KEYS} Jira keys are allowed per project"
        )));
    }
    let mut normalized: Vec<String> = Vec::with_capacity(keys.len());
    for key in keys {
        let key = key.trim().to_ascii_uppercase();
        if key.is_empty() {
            continue;
        }
        let (project, number) = match key.split_once('-') {
            Some((project, number)) => (project, Some(number)),
            None => (key.as_str(), None),
        };
        let valid_project = project.len() <= 20
            && project.starts_with(|c: char| c.is_ascii_uppercase())
            && project
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        let valid_number = number.is_none_or(|n| {
            !n.is_empty() && n.len() <= 12 && n.chars().all(|c| c.is_ascii_digit())
        });
        if !valid_project || !valid_number {
            return Err(StoreError::Invalid(format!(
                "{key} is not a Jira project key (APP) or issue key (APP-264)"
            )));
        }
        if !normalized.contains(&key) {
            normalized.push(key);
        }
    }
    Ok(normalized)
}
fn check_project_conflicts(
    connection: &Connection,
    id: Option<&str>,
    name: &str,
    keys: &[String],
) -> Result<(), StoreError> {
    for project in read_projects(connection).map_err(internal)? {
        if Some(project.id.as_str()) == id {
            continue;
        }
        if project.name.eq_ignore_ascii_case(name) {
            return Err(StoreError::Invalid(format!(
                "a project named {} already exists",
                project.name
            )));
        }
        if let Some(key) = keys.iter().find(|key| project.jira_keys.contains(key)) {
            return Err(StoreError::Invalid(format!(
                "{key} already belongs to project {}",
                project.name
            )));
        }
    }
    Ok(())
}
pub(crate) fn normalize_tags(tags: &[String]) -> Result<Vec<String>, StoreError> {
    let mut normalized: Vec<String> = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() {
            continue;
        }
        let part_valid = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && part.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
                })
        };
        let valid = tag.len() <= 64
            && match tag.split_once(':') {
                Some((key, value)) => part_valid(key) && part_valid(value),
                None => part_valid(&tag),
            };
        if !valid {
            return Err(StoreError::Invalid(format!(
                "tag {tag:?} must be a name or key:value using letters, digits, '.', '_' or '-'"
            )));
        }
        if !normalized.contains(&tag) {
            normalized.push(tag);
        }
    }
    if normalized.len() > MAX_TAGS {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_TAGS} tags are allowed"
        )));
    }
    Ok(normalized)
}
fn write_tags(connection: &Connection, task_id: &str, tags: &[String]) -> Result<(), StoreError> {
    connection
        .execute("DELETE FROM task_tags WHERE task_id=?1", [task_id])
        .map_err(internal)?;
    for tag in tags {
        connection
            .execute(
                "INSERT INTO task_tags(task_id,tag) VALUES(?1,?2)",
                params![task_id, tag],
            )
            .map_err(internal)?;
    }
    Ok(())
}
fn require_project(connection: &Connection, id: Option<&str>) -> Result<(), StoreError> {
    let Some(id) = id else { return Ok(()) };
    let exists = connection
        .query_row("SELECT 1 FROM projects WHERE id=?1", [id], |_| Ok(()))
        .optional()
        .map_err(internal)?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(StoreError::Invalid("project does not exist".into()))
    }
}
fn to_json<T: serde::Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|e| StoreError::Internal(e.to_string()))
}
fn now_utc() -> String {
    let now = chrono::Utc::now();
    let at = AS_OF
        .with(std::cell::Cell::get)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .filter(|at| *at < now)
        .unwrap_or(now);
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn internal(error: rusqlite::Error) -> StoreError {
    StoreError::Internal(error.to_string())
}
fn read_tracon_sync(connection: &Connection, available: bool) -> anyhow::Result<TraconSync> {
    connection
        .query_row(
            "SELECT last_attempt_at,last_success_at,error_code,error_message,following,follow_error FROM tracon_sync WHERE singleton=1",
            [],
            |r| {
                Ok(TraconSync {
                    available,
                    last_attempt_at: r.get(0)?,
                    last_success_at: r.get(1)?,
                    error_code: r.get(2)?,
                    error_message: r.get(3)?,
                    following: if available { r.get(4)? } else { None },
                    follow_error: if available { r.get(5)? } else { None },
                })
            },
        )
        .map_err(Into::into)
}
fn snapshot_row(connection: &Connection, work_id: &str) -> Result<Option<Snapshot>, StoreError> {
    connection
        .query_row(
            "SELECT tracon_title,tracon_state,tracon_change_state,tracon_change_url,tracon_holder,tracon_phase FROM tasks WHERE tracon_work_id=?1",
            [work_id],
            |r| {
                Ok(Snapshot {
                    title: r.get(0)?,
                    state: r.get(1)?,
                    change_state: r.get(2)?,
                    change_url: r.get(3)?,
                    holder: r.get(4)?,
                    phase: r.get(5)?,
                })
            },
        )
        .optional()
        .map_err(internal)
}
fn write_snapshot(
    connection: &Connection,
    work_id: &str,
    snapshot: &Snapshot,
    now: &str,
) -> Result<bool, StoreError> {
    let changed = connection
        .execute(
            "UPDATE tasks SET tracon_title=?1,tracon_state=?2,tracon_change_state=?3,tracon_change_url=?4,tracon_holder=?5,tracon_phase=?6,tracon_synced_at=?7 WHERE tracon_work_id=?8",
            params![
                snapshot.title,
                snapshot.state,
                snapshot.change_state,
                snapshot.change_url,
                snapshot.holder,
                snapshot.phase,
                now,
                work_id
            ],
        )
        .map_err(internal)?;
    Ok(changed > 0)
}
/// A Tracon work id: the item's id, or the 6 or more leading characters
/// `work/show` takes.
pub fn validate_work_id(id: &str) -> Result<(), StoreError> {
    let ok = (6..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(StoreError::Invalid(
            "A Tracon work item id is 6 to 64 letters, digits, '-' or '_'.".into(),
        ))
    }
}
/// A repository's remote URL as `work/create` takes it: `https://…`,
/// `ssh://…`, `git://…` or scp-like `user@host:path`. Returned trimmed.
pub fn validate_repo_remote(raw: &str) -> Result<String, StoreError> {
    let remote = raw.trim();
    let bad = || {
        StoreError::Invalid(
            "A repository is its remote URL, such as https://github.com/org/repo.git or git@github.com:org/repo.git.".into(),
        )
    };
    if remote.is_empty() || remote.len() > 2048 || remote.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    if let Ok(url) = Url::parse(remote)
        && ["https", "http", "ssh", "git"].contains(&url.scheme())
        && url.host_str().is_some_and(|h| !h.is_empty())
        && url.path().trim_matches('/').contains(|c: char| c != '/')
    {
        if url.password().is_some() {
            return Err(StoreError::Invalid(
                "A repository URL must not carry a password.".into(),
            ));
        }
        return Ok(remote.to_string());
    }
    // scp-like: [user@]host:path, with no scheme.
    if !remote.contains("://")
        && let Some((host, path)) = remote.split_once(':')
        && !host.is_empty()
        && !path.is_empty()
    {
        return Ok(remote.to_string());
    }
    Err(bad())
}
fn read_sync(connection: &Connection, refresh_in_progress: bool) -> anyhow::Result<Sync> {
    connection.query_row("SELECT site,account_email,last_attempt_at,last_success_at,error_code,issue_count,open_count,done_count FROM jira_sync WHERE singleton=1", [], |r| Ok(Sync { site:r.get(0)?,account_email:r.get(1)?,last_attempt_at:r.get(2)?,last_success_at:r.get(3)?,error_code:r.get(4)?,issue_count:r.get(5)?,open_count:r.get(6)?,done_count:r.get(7)?,refresh_in_progress })).map_err(Into::into)
}
const PROJECT_SELECT: &str = "SELECT id,name,position,target_on,jira_keys_json,created_at,updated_at,version,repo_remote FROM projects";
fn project_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    let keys: String = row.get(4)?;
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        target_on: row.get(3)?,
        jira_keys: parse_json(&keys, 4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        version: row.get(7)?,
        repo_remote: row.get(8)?,
    })
}
fn read_projects(connection: &Connection) -> rusqlite::Result<Vec<Project>> {
    connection
        .prepare(&format!("{PROJECT_SELECT} ORDER BY position"))?
        .query_map([], project_from_row)?
        .collect()
}
fn load_project(connection: &Connection, id: &str) -> Result<Option<Project>, StoreError> {
    connection
        .query_row(
            &format!("{PROJECT_SELECT} WHERE id=?1"),
            [id],
            project_from_row,
        )
        .optional()
        .map_err(internal)
}
fn task_local(
    connection: &Connection,
    id: &str,
) -> rusqlite::Result<Option<(i64, Option<String>)>> {
    connection
        .query_row(
            "SELECT version,jira_issue_id FROM tasks WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
}
fn load_task(
    connection: &Connection,
    id: &str,
    site: Option<&Url>,
) -> Result<Option<Task>, StoreError> {
    let Some(task) = connection
        .query_row(&format!("{TASK_SELECT} WHERE t.id=?1"), [id], |r| {
            task_from_row(r, site)
        })
        .optional()
        .map_err(internal)?
    else {
        return Ok(None);
    };
    let mut tasks = [task];
    let projects = read_projects(connection).map_err(internal)?;
    hydrate(connection, &mut tasks, &projects).map_err(internal)?;
    let [task] = tasks;
    Ok(Some(task))
}
fn load_tasks(
    connection: &Connection,
    items: &[crate::model::VersionedId],
    site: Option<&Url>,
) -> Result<Vec<Task>, StoreError> {
    items
        .iter()
        .map(|item| load_task(connection, &item.id, site)?.ok_or(StoreError::NotFound))
        .collect()
}
fn hydrate(
    connection: &Connection,
    tasks: &mut [Task],
    projects: &[Project],
) -> rusqlite::Result<()> {
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    if tasks.len() == 1 {
        let mut statement =
            connection.prepare("SELECT tag FROM task_tags WHERE task_id=?1 ORDER BY rowid")?;
        let rows = statement
            .query_map([&tasks[0].id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tags.insert(tasks[0].id.clone(), rows);
    } else {
        let mut statement =
            connection.prepare("SELECT task_id,tag FROM task_tags ORDER BY task_id,rowid")?;
        let rows = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        for row in rows {
            let (task_id, tag) = row?;
            tags.entry(task_id).or_default().push(tag);
        }
    }
    let by_key = |key: &str| {
        projects
            .iter()
            .find(|p| p.jira_keys.iter().any(|k| k.eq_ignore_ascii_case(key)))
    };
    for task in tasks.iter_mut() {
        task.tags = tags.remove(&task.id).unwrap_or_default();
        let Some(jira) = &task.jira else {
            task.effective_project_id = task.project_id.clone();
            task.project_source = task.project_id.as_ref().map(|_| "manual".into());
            continue;
        };
        let prefix = jira.key.split('-').next().unwrap_or_default();
        let mut derived = vec![format!("jira:{}", prefix.to_lowercase())];
        if let Some(parent) = &jira.parent {
            let kind = if parent.issue_type.as_deref() == Some("Epic") {
                "epic"
            } else {
                "parent"
            };
            derived.push(format!("{kind}:{}", parent.key.to_lowercase()));
        }
        derived.extend(
            jira.labels
                .iter()
                .map(|l| format!("label:{}", l.to_lowercase())),
        );
        task.jira_tags = derived;
        if task.project_id.is_some() {
            task.effective_project_id = task.project_id.clone();
            task.project_source = Some("manual".into());
        } else if let Some(project) = by_key(&jira.key)
            .or_else(|| jira.parent.as_ref().and_then(|p| by_key(&p.key)))
            .or_else(|| by_key(prefix))
        {
            task.effective_project_id = Some(project.id.clone());
            task.project_source = Some("jira".into());
        }
    }
    Ok(())
}
fn parse_json<T: serde::de::DeserializeOwned>(raw: &str, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(raw).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}
fn task_from_row(row: &rusqlite::Row<'_>, site: Option<&Url>) -> rusqlite::Result<Task> {
    let id: String = row.get(0)?;
    let jira_issue_id: Option<String> = row.get(1)?;
    let title_override: Option<String> = row.get(2)?;
    let links_json: String = row.get(9)?;
    let jira = if let Some(source_id) = row.get::<_, Option<String>>(13)? {
        let key: String = row.get(14)?;
        let url = site.map(|site| {
            let mut url = site.clone();
            url.path_segments_mut()
                .expect("configured site must be hierarchical")
                .push("browse")
                .push(&key);
            url.to_string()
        });
        let labels: String = row.get(23)?;
        let parent = row
            .get::<_, Option<String>>(24)?
            .map(|key| -> rusqlite::Result<ParentIssue> {
                Ok(ParentIssue {
                    key,
                    summary: row.get(25)?,
                    issue_type: row.get(26)?,
                })
            })
            .transpose()?;
        Some(JiraFact {
            id: source_id,
            key,
            summary: row.get(15)?,
            status_name: row.get(16)?,
            status_category: row.get(17)?,
            priority: row.get(18)?,
            issue_type: row.get(19)?,
            url,
            last_seen_at: row.get(20)?,
            present_in_latest: row.get::<_, i64>(21)? != 0,
            labels: parse_json(&labels, 23)?,
            parent,
        })
    } else {
        None
    };
    let title = title_override
        .clone()
        .or_else(|| jira.as_ref().map(|j| j.summary.clone()))
        .unwrap_or_default();
    Ok(Task {
        id,
        jira_issue_id,
        title_override,
        title,
        next_action: row.get(3)?,
        notes: row.get(4)?,
        state: row.get(5)?,
        today: row.get::<_, i64>(6)? != 0,
        waiting_for: row.get(7)?,
        review_on: row.get(8)?,
        links: parse_json(&links_json, 9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        version: row.get(12)?,
        jira,
        project_id: row.get(22)?,
        effective_project_id: None,
        project_source: None,
        tags: Vec::new(),
        jira_tags: Vec::new(),
        tracon: tracon_from_row(row)?,
    })
}

/// The linked Tracon work item's snapshot, from columns 27 on.
fn tracon_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<TraconLink>> {
    let Some(work_id) = row.get::<_, Option<String>>(27)? else {
        return Ok(None);
    };
    let snapshot = Snapshot {
        title: row.get(29)?,
        state: row.get(30)?,
        change_state: row.get(31)?,
        change_url: row.get(32)?,
        holder: row.get(33)?,
        phase: row.get(34)?,
    };
    Ok(Some(TraconLink {
        stage: snapshot.stage().to_string(),
        work_id,
        created: row.get::<_, i64>(28)? != 0,
        snapshot,
        synced_at: row.get(35)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy from an owner on an older build is read, migrated in memory,
    /// and left as it was on disk.
    #[test]
    fn a_read_copy_of_an_older_schema_is_migrated_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DATABASE);
        {
            let mut connection = Connection::open(&path).unwrap();
            for (index, step) in MIGRATIONS.iter().enumerate().take(3) {
                let tx = connection.transaction().unwrap();
                tx.execute_batch(step).unwrap();
                tx.pragma_update(None, "user_version", index as i64 + 1)
                    .unwrap();
                tx.commit().unwrap();
            }
            connection
                .execute(
                    "INSERT INTO tasks(id,title_override,state,created_at,updated_at) VALUES('t1','Old task','inbox','2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z')",
                    [],
                )
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();

        let store = Store::open_read_only(dir.path(), None).unwrap();
        assert!(store.read_only());
        let board = store.board("2026-12-05".into(), false).unwrap();
        assert_eq!(board.tasks[0].title, "Old task");
        assert!(board.read_only);
        assert_eq!(board.tracon.following, None);
        // query_only: SQLite refuses a write that got this far.
        assert!(
            store
                .create_project(crate::model::CreateProject {
                    name: "P".into(),
                    target_on: None,
                    jira_keys: vec![],
                })
                .is_err()
        );

        assert_eq!(std::fs::read(&path).unwrap(), before);
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [DATABASE]);
    }

    #[test]
    fn a_read_copy_of_a_newer_schema_or_none_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let err = Store::open_read_only(dir.path(), None).err().unwrap();
        assert!(err.to_string().contains("no read copy"), "{err}");
        let connection = Connection::open(dir.path().join(DATABASE)).unwrap();
        connection
            .pragma_update(None, "user_version", SCHEMA as i64 + 1)
            .unwrap();
        drop(connection);
        let err = Store::open_read_only(dir.path(), None).err().unwrap();
        assert!(err.to_string().contains("newer"), "{err}");
    }

    #[test]
    fn a_write_made_earlier_records_when_it_was_made() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), None).unwrap();
        let input = |title: &str| crate::model::CreateTask {
            title: title.into(),
            next_action: String::new(),
            notes: String::new(),
            links: vec![],
            project_id: None,
            tags: vec![],
        };
        let task = as_of(Some(1_796_000_000_000), || store.create(input("Queued"))).unwrap();
        assert_eq!(task.created_at, "2026-11-30T00:53:20.000Z");
        assert_eq!(task.updated_at, task.created_at);
        // The scope ends with the call, and a time to come is taken as now.
        let later = store.create(input("Now")).unwrap();
        assert!(later.created_at > task.created_at);
        let tomorrow = chrono::Utc::now().timestamp_millis() + 86_400_000;
        let future = as_of(Some(tomorrow), || store.create(input("Future"))).unwrap();
        assert!(future.created_at <= now_utc(), "{}", future.created_at);
    }
}
