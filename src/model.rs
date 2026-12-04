use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize};

/// A field that must be given, though it may be null: in an input that
/// replaces every field, leaving one out must not clear it.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

/// The schema of a `present` field: `#[schemars(required)]` alone describes
/// it as non-null, which leaves a client no way to send the null it accepts.
fn nullable<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<Option<T>>()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceIssue {
    pub id: String,
    pub key: String,
    pub summary: String,
    pub status_name: String,
    pub status_category: String,
    pub priority: Option<String>,
    pub issue_type: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub parent: Option<ParentIssue>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParentIssue {
    pub key: String,
    pub summary: Option<String>,
    pub issue_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub site: String,
    pub account_email: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct Link {
    pub label: String,
    /// An `http://` or `https://` URL without credentials.
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct CreateTask {
    /// The task's title; a new task starts in Inbox.
    pub title: String,
    /// The next physical step, in Markdown.
    #[serde(default)]
    #[schemars(extend("x-tracon-format" = "markdown"))]
    pub next_action: String,
    /// Notes, in Markdown.
    #[serde(default)]
    #[schemars(extend("x-tracon-format" = "markdown"))]
    pub notes: String,
    #[serde(default)]
    pub links: Vec<Link>,
    /// A project id from `projects`, or null for none.
    #[serde(default)]
    pub project_id: Option<String>,
    /// `name` or `key:value` tags, such as `person:sam`.
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct UpdateTask {
    /// The task's `version` as last read; a task changed since is refused.
    pub version: i64,
    /// A personal title; null follows the Jira summary (a task without a
    /// Jira issue needs one).
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub title_override: Option<String>,
    /// The next physical step, in Markdown.
    #[schemars(extend("x-tracon-format" = "markdown"))]
    pub next_action: String,
    /// Notes, in Markdown.
    #[schemars(extend("x-tracon-format" = "markdown"))]
    pub notes: String,
    /// One of inbox, next, waiting, later, done.
    pub state: String,
    /// Picked for Today; only a Next task can be.
    pub today: bool,
    /// Who or what the task waits on.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub waiting_for: Option<String>,
    /// The date (YYYY-MM-DD) to look at it again.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub review_on: Option<String>,
    pub links: Vec<Link>,
    /// The project chosen for the task, overriding a Jira match; null for none.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub project_id: Option<String>,
    /// The task's own tags (not its read-only `jira_tags`).
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct VersionedId {
    pub id: String,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct TriageInput {
    /// The tasks, each with its `version` as last read.
    pub items: Vec<VersionedId>,
    /// One of next, later, done.
    pub state: String,
    /// The review date (YYYY-MM-DD) to set, or null to clear it.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub review_on: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct AssignProject {
    /// The tasks, each with its `version` as last read.
    pub items: Vec<VersionedId>,
    /// A project id from `projects`, or null to clear the choice.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub project_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub target_on: Option<String>,
    pub jira_keys: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub version: i64,
    /// The repository "Start in Tracon" uses for its tasks: a remote URL.
    pub repo_remote: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct CreateProject {
    pub name: String,
    /// A target date, YYYY-MM-DD.
    #[serde(default)]
    pub target_on: Option<String>,
    /// Jira issue, epic or project keys whose issues belong to it.
    #[serde(default)]
    pub jira_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct UpdateProject {
    /// The project's `version` as last read.
    pub version: i64,
    pub name: String,
    /// A target date, YYYY-MM-DD, or null for none.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub target_on: Option<String>,
    pub jira_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ProjectOrder {
    /// Every project id, once each, in priority order.
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct DeleteProject {
    /// The project's `version` as last read.
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraFact {
    pub id: String,
    pub key: String,
    pub summary: String,
    pub status_name: String,
    pub status_category: String,
    pub priority: Option<String>,
    pub issue_type: Option<String>,
    /// The browse link; absent when no Jira site is configured.
    pub url: Option<String>,
    pub last_seen_at: String,
    pub present_in_latest: bool,
    pub labels: Vec<String>,
    pub parent: Option<ParentIssue>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub jira_issue_id: Option<String>,
    pub title_override: Option<String>,
    pub title: String,
    pub next_action: String,
    pub notes: String,
    pub state: String,
    pub today: bool,
    pub waiting_for: Option<String>,
    pub review_on: Option<String>,
    pub links: Vec<Link>,
    pub created_at: String,
    pub updated_at: String,
    pub version: i64,
    pub jira: Option<JiraFact>,
    pub project_id: Option<String>,
    pub effective_project_id: Option<String>,
    pub project_source: Option<String>,
    pub tags: Vec<String>,
    pub jira_tags: Vec<String>,
    /// The Tracon work item linked to the task, if any.
    pub tracon: Option<TraconLink>,
}

/// A Tracon work item as Workboard last saw it. Tracon owns all of it; it is
/// copied, never written back.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub title: Option<String>,
    /// As `work/show` says: `ready`, `blocked`, `in_session` or `closed`
    /// (or `deleted` once Tracon no longer has it).
    pub state: Option<String>,
    /// The published change's state: `published`, `merged` or `closed`.
    pub change_state: Option<String>,
    pub change_url: Option<String>,
    /// The session holding the item, if one does.
    pub holder: Option<String>,
    /// That session's phase (`plan`, `execute` or `review`), when known.
    pub phase: Option<String>,
}

pub const STAGES: [&str; 8] = [
    "ready",
    "blocked",
    "planning",
    "executing",
    "published",
    "merged",
    "closed",
    "deleted",
];

impl Snapshot {
    /// The item as `work/show`, `work/list` or an event renders it. The
    /// holder's phase comes from `sessions`, which only `work/show` lists;
    /// `phase` is kept when the item does not say.
    pub fn from_item(item: &serde_json::Value, phase: Option<String>) -> Self {
        let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
        let holder = text(&item["holder"]);
        let listed = holder.as_deref().and_then(|holder| {
            item["sessions"]
                .as_array()?
                .iter()
                .find(|s| s["id"].as_str() == Some(holder))
                .and_then(|s| text(&s["phase"]))
        });
        Self {
            title: text(&item["title"]),
            state: text(&item["state"]),
            change_state: text(&item["change"]["state"]),
            change_url: text(&item["change"]["url"]),
            phase: if holder.is_some() {
                listed.or(phase)
            } else {
                None
            },
            holder,
        }
    }

    /// The item marked as gone from Tracon, keeping what was last seen.
    pub fn deleted(mut self) -> Self {
        self.state = Some("deleted".into());
        self.holder = None;
        self.phase = None;
        self
    }

    /// Where the work stands, one of [`STAGES`]: a merged change wins, then
    /// a closed item, a published change, a holding session (planning while
    /// it plans), and otherwise ready or blocked.
    pub fn stage(&self) -> &'static str {
        let state = self.state.as_deref();
        if state == Some("deleted") {
            "deleted"
        } else if self.change_state.as_deref() == Some("merged") {
            "merged"
        } else if state == Some("closed") {
            "closed"
        } else if self.change_url.is_some() {
            "published"
        } else if self.holder.is_some() {
            if self.phase.as_deref() == Some("plan") {
                "planning"
            } else {
                "executing"
            }
        } else if state == Some("blocked") {
            "blocked"
        } else {
            "ready"
        }
    }
}

/// A task's link to a Tracon work item, and the item's last snapshot.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TraconLink {
    pub work_id: String,
    /// Workboard created the item (rather than linking an existing one).
    pub created: bool,
    /// One of ready, blocked, planning, executing, published, merged, closed
    /// or deleted, from the snapshot.
    pub stage: String,
    #[serde(flatten)]
    pub snapshot: Snapshot,
    pub synced_at: Option<String>,
}

/// The board's view of Tracon: whether it can reach it, and how the last
/// refresh of linked items went.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TraconSync {
    /// Running as a Tracon plugin with the node's socket. Without it the
    /// Tracon routes answer `tracon_needs_plugin_mode`.
    pub available: bool,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    /// Following Tracon's `events/subscribe`: `live`, `retrying` (see
    /// `follow_error`), `unsupported` (the node refused it, so linked items
    /// refresh on load and with Refresh Jira), or null before it starts.
    pub following: Option<String>,
    pub follow_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Sync {
    pub site: Option<String>,
    pub account_email: Option<String>,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub error_code: Option<String>,
    pub issue_count: i64,
    pub open_count: i64,
    pub done_count: i64,
    pub refresh_in_progress: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Board {
    pub local_date: String,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub sync: Sync,
    pub tracon: TraconSync,
    /// This board is a read copy of data another Tracon node owns: it shows
    /// the board as that node last sent it and refuses every change.
    #[serde(default)]
    pub read_only: bool,
}

/// `board`: every filter is optional, and all given must match.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardQuery {
    /// A project id: tasks whose project (chosen, or matched by Jira key) is
    /// it. `none` for tasks with no project.
    #[serde(default)]
    pub project: Option<String>,
    /// A tag the task carries, its own or a Jira tag such as `jira:app`.
    #[serde(default)]
    pub tag: Option<String>,
    /// One of inbox, next, waiting, later, done.
    #[serde(default)]
    pub state: Option<String>,
    /// `linked`: tasks with a Tracon work item. `merged_open`: tasks whose
    /// item's change merged but that are not done here yet.
    #[serde(default)]
    pub tracon: Option<String>,
}

/// An operation that takes no arguments.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

/// A task by its Workboard id.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct TaskRef {
    /// The task's Workboard id (not its Jira key).
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct TaskUpdate {
    /// The task's Workboard id (not its Jira key).
    pub id: String,
    /// Every field is replaced: send them all, as `task` returns them, with
    /// your changes.
    #[serde(flatten)]
    pub task: UpdateTask,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ProjectUpdate {
    /// The project's id.
    pub id: String,
    #[serde(flatten)]
    pub project: UpdateProject,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ProjectDelete {
    /// The project's id.
    pub id: String,
    #[serde(flatten)]
    pub project: DeleteProject,
}

/// `task_tracon_start`: create a Tracon work item for a task and link it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraconStart {
    /// The task's Workboard id (not its Jira key).
    pub id: String,
    /// The repository's remote URL; left out, the task's project's
    /// repository.
    #[serde(default)]
    pub repo_remote: Option<String>,
    /// Also save `repo_remote` as the task's project's repository; only when
    /// the project has none yet.
    #[serde(default)]
    pub save_to_project: bool,
}

/// `task_tracon_link`: link a task to an existing Tracon work item.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraconLinkInput {
    /// The task's Workboard id (not its Jira key).
    pub id: String,
    /// The Tracon work item's id, or 6 or more of its leading characters.
    pub work_id: String,
}

/// `task_tracon_unlink`: forget a task's Tracon work item. The item itself
/// is left alone.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraconUnlink {
    /// The task's Workboard id (not its Jira key).
    pub id: String,
    /// The work id the task is linked to now, as `task` shows it.
    pub work_id: String,
}

/// `project_set_repo`: a project's default repository for "Start in Tracon".
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRepo {
    /// The project's id.
    pub id: String,
    /// The project's `version` as last read.
    pub version: i64,
    /// A remote URL (`https://…`, `ssh://…` or `git@host:org/repo.git`), or
    /// null to clear it.
    #[serde(deserialize_with = "present")]
    #[schemars(required, schema_with = "nullable::<String>")]
    pub repo_remote: Option<String>,
}
