//! The operation table: every board operation, named, routed and described
//! once. The HTTP API (`http::api`) registers one route per entry, and every
//! MCP surface (`serve`'s tools, the stdio `mcp` mode, the `op` command)
//! lists one tool per entry, so the two cannot drift apart. Both run an
//! operation through [`run`], over the same store functions.
//!
//! An HTTP request's arguments are its path parameters plus its JSON body
//! (or, for a `GET`, its query string); a tool's are one JSON object with
//! the same names. `PUT /api/tasks/{id}` with body `{"version": 3, ...}` is
//! tool `task_update` with `{"id": "...", "version": 3, ...}`.

use schemars::{JsonSchema, generate::SchemaSettings};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use std::sync::Arc;

use crate::model::{
    AssignProject, BoardQuery, CreateProject, CreateTask, NoArgs, ProjectDelete, ProjectOrder,
    ProjectRepo, ProjectUpdate, TaskRef, TaskUpdate, TraconLinkInput, TraconStart, TraconUnlink,
    TriageInput,
};
use crate::store::{Store, StoreError};
use crate::tracon::{self, Node, TraconError};

pub struct Op {
    /// The tool name, unprefixed.
    pub name: &'static str,
    /// The HTTP method of its route.
    pub method: &'static str,
    /// Its route, in axum's syntax; `{name}` segments are arguments.
    pub path: &'static str,
    /// The HTTP status of a success.
    pub status: u16,
    /// Changes the board. Writes are offered for approval, never applied
    /// on an agent's word alone.
    pub write: bool,
    /// How a call is answered on a Tracon node that holds only a read copy
    /// of the data (`replica` on its `[[tool]]` in `tracon-plugin.toml`).
    pub replica: Replica,
    pub description: &'static str,
    schema: fn() -> Value,
}

/// How Tracon answers a call to a tool on a node that does not own the
/// channel's Workboard data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replica {
    /// From that node's read copy.
    Read,
    /// Sent to the owner, and held for it while it is away: a change that
    /// can wait, whose card the operator answers on the owner.
    Queue,
    /// Sent to the owner, and refused while it is away: a change whose
    /// caller needs the real answer now.
    Owner,
}

impl Replica {
    /// As the manifest spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Queue => "queue",
            Self::Owner => "owner",
        }
    }
}

impl Op {
    /// The JSON schema of its arguments, with nested types inlined.
    pub fn input_schema(&self) -> Value {
        (self.schema)()
    }

    /// The names of its path parameters, in order.
    pub fn path_params(&self) -> Vec<&'static str> {
        self.path
            .split('/')
            .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
            .collect()
    }
}

fn schema<T: JsonSchema>() -> Value {
    let generator = SchemaSettings::draft2020_12()
        .with(|s| s.inline_subschemas = true)
        .with_transform(schemars::transform::RecursiveTransform(drop_null_default))
        .into_generator();
    let mut schema =
        serde_json::to_value(generator.into_root_schema_for::<T>()).unwrap_or_else(|_| json!({}));
    if let Some(o) = schema.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
        o.entry("type").or_insert_with(|| json!("object"));
        o.entry("properties").or_insert_with(|| json!({}));
    }
    schema
}

/// Drops a `default` of null, which schemars writes for an optional field:
/// it tells a caller nothing, and `tracon-plugin.toml` declares each schema
/// in TOML, which has no null.
fn drop_null_default(schema: &mut schemars::Schema) {
    if schema.get("default").is_some_and(Value::is_null) {
        schema.remove("default");
    }
}

macro_rules! op {
    ($name:literal, $method:literal $path:literal => $status:literal, $ty:ty, $write:literal, $replica:ident, $description:literal) => {
        Op {
            name: $name,
            method: $method,
            path: $path,
            status: $status,
            write: $write,
            replica: Replica::$replica,
            description: $description,
            schema: schema::<$ty>,
        }
    };
}

pub const OPS: &[Op] = &[
    op!(
        "board", "GET" "/api/board" => 200, BoardQuery, false, Read,
        "The board: projects in priority order, tasks (each with its id, version, state, Today flag, next action, notes, tags, review date, project, the Jira facts of its issue and its linked Tracon work item with its stage) and the last Jira and Tracon refreshes. Filter by project, tag, state or Tracon link."
    ),
    op!(
        "task", "GET" "/api/tasks/{id}" => 200, TaskRef, false, Read,
        "One task by its Workboard id, as `board` lists it."
    ),
    op!(
        "projects", "GET" "/api/projects" => 200, NoArgs, false, Read,
        "The projects in priority order, each with its id, version, target date and Jira keys."
    ),
    op!(
        "task_create", "POST" "/api/tasks" => 201, CreateTask, true, Queue,
        "Add a task to Inbox, not tied to Jira."
    ),
    op!(
        "task_update", "PUT" "/api/tasks/{id}" => 200, TaskUpdate, true, Queue,
        "Replace a task's own fields: state, Today, next action, notes, tags, waiting for, review date, links, project and personal title. Send every field as `task` returns it, with your changes, and its version. Jira facts are read-only."
    ),
    op!(
        "task_triage", "POST" "/api/tasks/triage" => 200, TriageInput, true, Queue,
        "Move tasks to Next, Later or Done and set or clear their review date. Moving off Next clears Today."
    ),
    op!(
        "task_assign_project", "POST" "/api/tasks/project" => 200, AssignProject, true, Queue,
        "Choose a project for tasks, overriding a Jira match, or clear the choice."
    ),
    op!(
        "project_create", "POST" "/api/projects" => 201, CreateProject, true, Queue,
        "Add a project, last in priority."
    ),
    op!(
        "project_update", "PUT" "/api/projects/{id}" => 200, ProjectUpdate, true, Queue,
        "Rename a project or change its target date or Jira keys."
    ),
    op!(
        "project_delete", "DELETE" "/api/projects/{id}" => 204, ProjectDelete, true, Queue,
        "Delete a project. Tasks that chose it lose the choice."
    ),
    op!(
        "project_order", "POST" "/api/projects/order" => 200, ProjectOrder, true, Queue,
        "Set the projects' priority order. List every project once."
    ),
    op!(
        "project_set_repo", "PUT" "/api/projects/{id}/repo" => 200, ProjectRepo, true, Queue,
        "Set or clear a project's repository (its remote URL): where \"Start in Tracon\" creates work items for the project's tasks."
    ),
    op!(
        "task_tracon_start", "POST" "/api/tasks/{id}/tracon/start" => 200, TraconStart, true, Owner,
        "Start a task in Tracon: create one work item in the repository's project, titled with the Jira key and summary (or the task's title), its body the Jira link, the Jira description (read through jira-review) and the task's next action and notes, and link it to the task. Refused when the task already has an item. Under Tracon only."
    ),
    op!(
        "task_tracon_link", "POST" "/api/tasks/{id}/tracon/link" => 200, TraconLinkInput, true, Owner,
        "Link a task to an existing Tracon work item by its id, checked with Tracon first. Under Tracon only."
    ),
    op!(
        "task_tracon_unlink", "POST" "/api/tasks/{id}/tracon/unlink" => 200, TraconUnlink, true, Queue,
        "Forget a task's Tracon work item. Only Workboard's link is cleared; the item stays in Tracon as it is."
    ),
];

/// The operations that call the Tracon node, run by [`run_with_node`].
pub const NODE_OPS: [&str; 2] = ["task_tracon_start", "task_tracon_link"];

/// HTTP routes that are deliberately not tools, each with why.
pub const HTTP_ONLY: &[(&str, &str, &str)] = &[
    (
        "POST",
        "/api/jira/refresh",
        "A refresh reads Jira as Workboard itself: under Tracon it calls jira-review's `search` \
         through the node as this plugin, a call the node never holds for a card, and standalone it \
         runs jira-review with the person's own credential. An agent's call would borrow that \
         access. An agent that wants fresh Jira facts calls jira-review's `search` under its own \
         policy instead.",
    ),
    (
        "POST",
        "/api/tracon/refresh",
        "A refresh reads the linked Tracon work items as Workboard itself, through the node's \
         `work/list` and `work/show`, and changes only the board's copy of them. An agent reads \
         the items with Tracon's own work tools instead, under its own policy.",
    ),
    (
        "GET",
        "/api/tracon/changes",
        "How an open page hears that a linked item changed: a counter it polls, and how following \
         Tracon's events goes. It carries no board data; an agent reads `board` or `task`.",
    ),
];

/// Tools that are deliberately not HTTP routes, each with why.
pub const TOOL_ONLY: &[(&str, &str)] = &[(
    "proposal_status",
    "Standalone `mcp` only: how an agent hears what the person decided in `workboard review`. \
     Plugin mode needs none, since the node's card is the review.",
)];

pub fn find(name: &str) -> Option<&'static Op> {
    OPS.iter().find(|op| op.name == name)
}

#[derive(Debug)]
pub enum OpError {
    Unknown(String),
    /// A write on a read copy of data another Tracon node owns.
    ReadOnly,
    BadInput(String),
    Store(StoreError),
    Tracon(TraconError),
}

impl From<StoreError> for OpError {
    fn from(err: StoreError) -> Self {
        Self::Store(err)
    }
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(name) => write!(f, "no operation {name}"),
            Self::ReadOnly => f.write_str(crate::replica::READ_ONLY),
            Self::BadInput(message) => f.write_str(message),
            Self::Store(err) => err.fmt(f),
            Self::Tracon(err) => err.fmt(f),
        }
    }
}

impl OpError {
    /// The HTTP status, error code and message the API answers with; a tool
    /// that fails answers the same code and message.
    pub fn parts(&self) -> (u16, &'static str, String) {
        match self {
            Self::Unknown(_) => (404, "not_found", "API route not found.".into()),
            Self::ReadOnly => (409, "read_only", crate::replica::READ_ONLY.into()),
            Self::BadInput(message) => (400, "invalid_request", message.clone()),
            Self::Store(StoreError::Invalid(message)) => (400, "invalid_request", message.clone()),
            Self::Store(StoreError::NotFound) => (404, "not_found", "Not found.".into()),
            Self::Store(StoreError::Conflict) => (
                409,
                "task_conflict",
                "This changed elsewhere. Reload it before saving.".into(),
            ),
            Self::Store(StoreError::IdentityChanged) => (
                502,
                "jira_identity_changed",
                "Tracon's Jira account or site changed from the one this board is bound to.".into(),
            ),
            Self::Store(StoreError::Internal(_)) => {
                (500, "internal_error", "Local data is unavailable.".into())
            }
            Self::Tracon(err) => {
                let status = match err.code {
                    "tracon_needs_plugin_mode" => 409,
                    "tracon_not_found" => 404,
                    "tracon_refused" | "tracon_forbidden" => 403,
                    _ => 502,
                };
                (status, err.code, err.message.clone())
            }
        }
    }

    /// The JSON error body, as the HTTP API answers it.
    pub fn body(&self) -> Value {
        let (_, code, message) = self.parts();
        json!({ "error": code, "message": message })
    }
}

pub fn input<T: DeserializeOwned>(args: &Value) -> Result<T, OpError> {
    let args = if args.is_null() {
        json!({})
    } else {
        args.clone()
    };
    serde_json::from_value(args).map_err(|e| OpError::BadInput(format!("invalid arguments: {e}")))
}

fn out<T: Serialize>(value: T) -> Result<Value, OpError> {
    serde_json::to_value(value).map_err(|e| OpError::Store(StoreError::Internal(e.to_string())))
}

const STATES: [&str; 5] = ["inbox", "next", "waiting", "later", "done"];

/// What an operation runs against.
pub struct Ctx<'a> {
    pub store: &'a Store,
    /// A Jira refresh is running in this process, for `board`'s sync.
    pub refresh_in_progress: bool,
}

fn board(ctx: &Ctx, query: BoardQuery) -> Result<Value, OpError> {
    if let Some(state) = query.state.as_deref()
        && !STATES.contains(&state)
    {
        return Err(OpError::BadInput(
            "state must be inbox, next, waiting, later or done".into(),
        ));
    }
    if let Some(tracon) = query.tracon.as_deref()
        && !["linked", "merged_open"].contains(&tracon)
    {
        return Err(OpError::BadInput(
            "tracon must be linked or merged_open".into(),
        ));
    }
    let local_date = chrono::Local::now().date_naive().to_string();
    let mut board = ctx
        .store
        .board(local_date, ctx.refresh_in_progress)
        .map_err(|e| OpError::Store(StoreError::Internal(e.to_string())))?;
    let tag = query.tag.as_deref().map(|t| t.trim().to_lowercase());
    board.tasks.retain(|task| {
        let project = match query.project.as_deref() {
            None => true,
            Some("none") => task.effective_project_id.is_none(),
            Some(id) => task.effective_project_id.as_deref() == Some(id),
        };
        let tagged = tag
            .as_deref()
            .is_none_or(|tag| task.tags.iter().chain(&task.jira_tags).any(|t| t == tag));
        let state = query.state.as_deref().is_none_or(|s| task.state == s);
        let tracon = match query.tracon.as_deref() {
            None => true,
            Some("linked") => task.tracon.is_some(),
            Some(_) => {
                task.state != "done" && task.tracon.as_ref().is_some_and(|t| t.stage == "merged")
            }
        };
        project && tagged && state && tracon
    });
    out(board)
}

/// A write refused on a read copy, before it reads its arguments.
pub fn refuse_on_read_copy(store: &Store, name: &str) -> Result<(), OpError> {
    if store.read_only() && find(name).is_some_and(|op| op.write) {
        return Err(OpError::ReadOnly);
    }
    Ok(())
}

/// Run operation `name` with `args`, as the caller in front of it: the
/// operator's page, an approved tool call, or a person at the terminal.
/// Callers decide who may; this only does it.
pub fn run(ctx: &Ctx, name: &str, args: &Value) -> Result<Value, OpError> {
    let store = ctx.store;
    refuse_on_read_copy(store, name)?;
    match name {
        "board" => board(ctx, input(args)?),
        "task" => out(store.task(&input::<TaskRef>(args)?.id)?),
        "projects" => {
            input::<NoArgs>(args)?;
            out(store.projects()?)
        }
        "task_create" => out(store.create(input::<CreateTask>(args)?)?),
        "task_update" => {
            let TaskUpdate { id, task } = input(args)?;
            out(store.update(&id, task)?)
        }
        "task_triage" => out(store.triage(input::<TriageInput>(args)?)?),
        "task_assign_project" => out(store.assign_project(input::<AssignProject>(args)?)?),
        "project_create" => out(store.create_project(input::<CreateProject>(args)?)?),
        "project_update" => {
            let ProjectUpdate { id, project } = input(args)?;
            out(store.update_project(&id, project)?)
        }
        "project_delete" => {
            let ProjectDelete { id, project } = input(args)?;
            store.delete_project(&id, project.version)?;
            Ok(json!({ "deleted": id }))
        }
        "project_order" => out(store.order_projects(&input::<ProjectOrder>(args)?.ids)?),
        "project_set_repo" => {
            let ProjectRepo {
                id,
                version,
                repo_remote,
            } = input(args)?;
            out(store.set_project_repo(&id, version, repo_remote.as_deref())?)
        }
        "task_tracon_unlink" => {
            let TraconUnlink { id, work_id } = input(args)?;
            out(store.unlink_tracon(&id, &work_id)?)
        }
        // These call the node: `run_with_node`, in plugin mode only.
        "task_tracon_start" => {
            input::<TraconStart>(args)?;
            Err(OpError::Tracon(tracon::needs_plugin_mode()))
        }
        "task_tracon_link" => {
            input::<TraconLinkInput>(args)?;
            Err(OpError::Tracon(tracon::needs_plugin_mode()))
        }
        other => Err(OpError::Unknown(other.to_string())),
    }
}

/// Run operation `name` as [`run`] does, with the node at `node` for the
/// operations that call it ([`NODE_OPS`]). Without a node those answer
/// `tracon_needs_plugin_mode`.
pub async fn run_with_node(
    store: Arc<Store>,
    refresh_in_progress: bool,
    node: Option<&Node>,
    name: &str,
    args: Value,
) -> Result<Value, OpError> {
    refuse_on_read_copy(&store, name)?;
    if NODE_OPS.contains(&name) {
        let node = node.ok_or_else(|| OpError::Tracon(tracon::needs_plugin_mode()))?;
        return match name {
            "task_tracon_start" => out(tracon::start(store, node, input(&args)?).await?),
            _ => out(tracon::link(store, node, input(&args)?).await?),
        };
    }
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        let ctx = Ctx {
            store: &store,
            refresh_in_progress,
        };
        run(&ctx, &name, &args)
    })
    .await
    .map_err(|e| OpError::Store(StoreError::Internal(e.to_string())))?
}

/// The tools, as `tools/list` answers them. `write_note` ends each write's
/// description: how this surface applies it.
pub fn tools(write_note: &str) -> Vec<Value> {
    OPS.iter()
        .map(|op| {
            let description = if op.write {
                format!("{} {write_note}", op.description)
            } else {
                op.description.to_string()
            };
            json!({
                "name": op.name,
                "description": description,
                "inputSchema": op.input_schema(),
                "annotations": {
                    "readOnlyHint": !op.write,
                    "destructiveHint": op.write && op.method != "POST",
                    "idempotentHint": !op.write,
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}
