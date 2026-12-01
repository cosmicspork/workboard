//! Tracon work items, linked to tasks. Workboard owns the link; Tracon never
//! hears of Workboard. Under Tracon with `--node-socket`, Workboard calls the
//! node as itself:
//!
//! - "Start in Tracon" creates one item with `work/create`, its `origin_ref`
//!   the task's id, and links it. A Jira task's description is read with
//!   `tools/call jira-review__issue`, read-only.
//! - Linking an existing item checks it with `work/show`.
//! - A refresh reads the items Workboard created with
//!   `work/list { origin: "self" }`, and every other linked item with
//!   `work/show`, and replaces each task's snapshot.
//!
//! Nothing here writes to a Tracon item after creating it, and nothing
//! changes a task's own fields: a task's state is never moved automatically.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::model::{Snapshot, Task, TraconLinkInput, TraconStart};
use crate::ops::OpError;
use crate::store::{self, Store, StoreError};

/// This plugin's name, as the node stamps it on items it creates.
const PLUGIN: &str = "workboard";
/// jira-review's issue read, as the node offers it.
pub const JIRA_ISSUE_TOOL: &str = "jira-review__issue";
/// The most a Jira description adds to an item's body.
const MAX_DESCRIPTION: usize = 32 * 1024;
/// The largest answer read from the node.
const ANSWER_LIMIT: usize = 8 * 1024 * 1024;

/// The way to the node's plugin socket.
#[derive(Clone, Debug)]
pub struct Node {
    pub socket: PathBuf,
    /// `TRACON_PLUGIN_TOKEN`.
    pub token: String,
    /// Passed as jira-review's `profile`, as a Jira refresh does.
    pub jira_profile: Option<String>,
}

/// Why Tracon could not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraconError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for TraconError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn fail(code: &'static str, message: impl Into<String>) -> TraconError {
    TraconError {
        code,
        message: message.into(),
    }
}

/// Without a node socket: standalone, or a node too old to pass one.
pub fn needs_plugin_mode() -> TraconError {
    fail(
        "tracon_needs_plugin_mode",
        "Tracon work items need Workboard running as a Tracon plugin, started with the node's socket. Install Workboard in Tracon, or update Tracon, then restart it.",
    )
}

/// At most 300 characters of a message from elsewhere.
fn detail(text: Option<&str>) -> String {
    text.unwrap_or_default().trim().chars().take(300).collect()
}

impl Node {
    /// One JSON-RPC call on the node's socket: its `result`, or why not.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, TraconError> {
        let unreachable = || {
            fail(
                "tracon_unavailable",
                "Tracon's node socket did not answer. Restart Workboard in Tracon, then try again.",
            )
        };
        let client = reqwest::Client::builder()
            .unix_socket(self.socket.clone())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| unreachable())?;
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        // The host is not looked up: the request goes to the socket.
        let mut response = client
            .post("http://tracon/")
            .bearer_auth(&self.token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(request.to_string())
            .send()
            .await
            .map_err(|_| unreachable())?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unreachable())? {
            if body.len() + chunk.len() > ANSWER_LIMIT {
                return Err(fail(
                    "tracon_invalid_response",
                    "Tracon's answer exceeded its size limit.",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(forbidden());
        }
        let reply: Value = serde_json::from_slice(&body).map_err(|_| {
            fail(
                "tracon_invalid_response",
                "Tracon returned an invalid response.",
            )
        })?;
        if let Some(e) = reply.get("error").filter(|e| !e.is_null()) {
            return Err(node_error(method, e));
        }
        reply
            .get("result")
            .filter(|r| r.is_object())
            .cloned()
            .ok_or_else(|| {
                fail(
                    "tracon_invalid_response",
                    "Tracon returned an invalid response.",
                )
            })
    }
}

fn forbidden() -> TraconError {
    fail(
        "tracon_forbidden",
        "Tracon refused Workboard's token on its node socket. Restart Workboard in Tracon, then try again.",
    )
}

/// A JSON-RPC error from the node.
fn node_error(method: &str, e: &Value) -> TraconError {
    let message = detail(e["message"].as_str());
    match e["code"].as_i64() {
        Some(-32003) => {
            let why = match e["data"]["decision"].as_str() {
                Some("asked") => " (the policy would ask; a plugin's call is never held)",
                _ => "",
            };
            fail(
                "tracon_refused",
                format!("Tracon's policy did not let Workboard call {method}{why}: {message}"),
            )
        }
        Some(-32601) => fail(
            "tracon_unsupported",
            format!(
                "This Tracon node does not answer Workboard's {method}: {message}. Update Tracon, then restart Workboard in Tracon."
            ),
        ),
        Some(-32602) if message.contains("no work item") => {
            fail("tracon_not_found", format!("Tracon has {message}"))
        }
        Some(-32001) => forbidden(),
        _ => fail(
            "tracon_failed",
            format!("Tracon could not do Workboard's {method}: {message}"),
        ),
    }
}

/// The item's title and body for task `task`.
pub fn item_text(task: &Task, description: Option<&str>) -> (String, String) {
    let title = match &task.jira {
        Some(jira) => format!("{}: {}", jira.key, task.title),
        None => task.title.clone(),
    };
    let mut body = String::new();
    if let Some(jira) = &task.jira {
        match &jira.url {
            Some(url) => body.push_str(&format!("Jira: [{}]({url})\n", jira.key)),
            None => body.push_str(&format!("Jira: {}\n", jira.key)),
        }
        if let Some(description) = description.map(str::trim).filter(|d| !d.is_empty()) {
            let description: String = description.chars().take(MAX_DESCRIPTION).collect();
            body.push_str("\n## Description (from Jira)\n\n");
            body.push_str(&description);
            body.push('\n');
        }
    }
    if !task.next_action.trim().is_empty() {
        body.push_str("\n## Next action\n\n");
        body.push_str(task.next_action.trim());
        body.push('\n');
    }
    if !task.notes.trim().is_empty() {
        body.push_str("\n## Notes\n\n");
        body.push_str(task.notes.trim());
        body.push('\n');
    }
    (title, body.trim_start().to_string())
}

/// jira-review's `issue` answer's description, read from `structuredContent`
/// or the JSON text in `content[0].text`.
fn description_of(result: &Value) -> Option<String> {
    let issue = match result.get("structuredContent").filter(|v| v.is_object()) {
        Some(v) => v.clone(),
        None => serde_json::from_str(result["content"][0]["text"].as_str()?).ok()?,
    };
    issue["description"].as_str().map(str::to_owned)
}

/// The repository a start uses: the one given, or the task's project's.
pub fn repo_for(
    store: &Store,
    task: &Task,
    given: Option<&str>,
) -> Result<(String, Option<crate::model::Project>), OpError> {
    let project = match task.effective_project_id.as_deref() {
        Some(id) => store.projects()?.into_iter().find(|p| p.id == id),
        None => None,
    };
    let remote = match given.map(str::trim).filter(|r| !r.is_empty()) {
        Some(given) => store::validate_repo_remote(given)?,
        None => project
            .as_ref()
            .and_then(|p| p.repo_remote.clone())
            .ok_or_else(|| {
                OpError::BadInput(
                    "Choose a repository: give repo_remote, or set one on the task's project."
                        .into(),
                )
            })?,
    };
    Ok((remote, project))
}

/// Refuse a start or link on a task that already has an item.
pub fn unlinked(task: &Task) -> Result<(), OpError> {
    match &task.tracon {
        Some(link) => Err(OpError::BadInput(format!(
            "This task is already linked to Tracon work item {}.",
            link.work_id
        ))),
        None => Ok(()),
    }
}

/// One start at a time, so two clicks cannot create two items for one task.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| OpError::Store(StoreError::Internal(e.to_string())))?
}

/// `task_tracon_start`.
pub async fn start(store: Arc<Store>, node: &Node, input: TraconStart) -> Result<Task, OpError> {
    let _one = STARTING.lock().await;
    let (task, remote, project) = {
        let store = store.clone();
        let input = input.clone();
        blocking(move || {
            let task = store.task(&input.id)?;
            unlinked(&task)?;
            let (remote, project) = repo_for(&store, &task, input.repo_remote.as_deref())?;
            Ok((task, remote, project))
        })
        .await?
    };
    let description = match &task.jira {
        Some(jira) => {
            let mut arguments = json!({ "key": jira.key });
            if let Some(profile) = &node.jira_profile {
                arguments["profile"] = json!(profile);
            }
            let read = node
                .call(
                    "tools/call",
                    json!({ "name": JIRA_ISSUE_TOOL, "arguments": arguments }),
                )
                .await;
            match read {
                Ok(result) if result["isError"] != true => description_of(&result),
                // The item is still worth creating; the Jira link is in it.
                Ok(_) | Err(_) => {
                    eprintln!(
                        "workboard: could not read {}'s description through Tracon; starting without it",
                        jira.key
                    );
                    None
                }
            }
        }
        None => None,
    };
    let (title, body) = item_text(&task, description.as_deref());
    let item = node
        .call(
            "work/create",
            json!({ "title": title, "body": body, "project": remote, "origin_ref": task.id }),
        )
        .await
        .map_err(OpError::Tracon)?;
    let work_id = item["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            OpError::Tracon(fail(
                "tracon_invalid_response",
                "Tracon created the item but did not say its id.",
            ))
        })?
        .to_string();
    let snapshot = Snapshot::from_item(&item, None);
    blocking(move || {
        let task = store.link_tracon(&task.id, &work_id, true, &snapshot, &now())?;
        if input.save_to_project
            && let Some(project) = project.filter(|p| p.repo_remote.is_none())
        {
            store.set_project_repo(&project.id, project.version, Some(&remote))?;
        }
        Ok(task)
    })
    .await
}

/// `task_tracon_link`.
pub async fn link(store: Arc<Store>, node: &Node, input: TraconLinkInput) -> Result<Task, OpError> {
    store::validate_work_id(input.work_id.trim())?;
    {
        let store = store.clone();
        let id = input.id.clone();
        blocking(move || unlinked(&store.task(&id)?)).await?;
    }
    let item = node
        .call("work/show", json!({ "id": input.work_id.trim() }))
        .await
        .map_err(OpError::Tracon)?;
    let work_id = item["id"]
        .as_str()
        .unwrap_or(input.work_id.trim())
        .to_string();
    let created = item["origin"]["plugin"].as_str() == Some(PLUGIN);
    let snapshot = Snapshot::from_item(&item, None);
    blocking(move || Ok(store.link_tracon(&input.id, &work_id, created, &snapshot, &now())?)).await
}

/// Refresh every linked task's snapshot: the items this plugin created from
/// one `work/list { origin: "self" }`, the rest (and any the list missed)
/// with `work/show`. An item Tracon no longer has is marked deleted, and its
/// link kept. The outcome is recorded on the board.
pub async fn refresh(store: Arc<Store>, node: &Node) -> Result<usize, TraconError> {
    let outcome = refresh_links(&store, node).await;
    let at = now();
    let recorded = {
        let store = store.clone();
        let error = outcome
            .as_ref()
            .err()
            .map(|e| (e.code.to_string(), e.message.clone()));
        tokio::task::spawn_blocking(move || {
            store.record_tracon_sync(&at, error.as_ref().map(|(c, m)| (c.as_str(), m.as_str())))
        })
        .await
    };
    if !matches!(recorded, Ok(Ok(_))) {
        eprintln!("workboard: could not record the Tracon refresh");
    }
    if let Err(e) = &outcome {
        eprintln!(
            "workboard: Tracon refresh failed ({}): {}",
            e.code, e.message
        );
    }
    outcome
}

fn local(e: impl std::fmt::Display) -> TraconError {
    fail("tracon_failed", format!("Workboard's data: {e}"))
}

async fn refresh_links(store: &Arc<Store>, node: &Node) -> Result<usize, TraconError> {
    let links = {
        let store = store.clone();
        tokio::task::spawn_blocking(move || store.tracon_links())
            .await
            .map_err(local)?
            .map_err(local)?
    };
    if links.is_empty() {
        return Ok(0);
    }
    let mut seen: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    if links.iter().any(|(_, _, created)| *created) {
        let listed = node
            .call(
                "work/list",
                json!({ "origin": "self", "state": "all", "limit": 100 }),
            )
            .await?;
        for item in listed["items"].as_array().into_iter().flatten() {
            if let Some(id) = item["id"].as_str() {
                seen.insert(id.to_string(), item.clone());
            }
        }
    }
    let mut updated = 0;
    for (work_id, _task, _created) in &links {
        let listed = seen.get(work_id);
        // A holder's phase is only in `work/show`'s sessions.
        let needs_show = listed.is_none_or(|item| item["holder"].is_string());
        let snapshot = if needs_show {
            match node.call("work/show", json!({ "id": work_id })).await {
                Ok(item) => Snapshot::from_item(&item, None),
                Err(e) if e.code == "tracon_not_found" => {
                    let last = current_snapshot(store, work_id).await?;
                    last.deleted()
                }
                Err(e) => return Err(e),
            }
        } else {
            Snapshot::from_item(listed.expect("listed"), None)
        };
        let store = store.clone();
        let work_id = work_id.clone();
        let at = now();
        if tokio::task::spawn_blocking(move || store.update_snapshot(&work_id, &snapshot, &at))
            .await
            .map_err(local)?
            .map_err(local)?
        {
            updated += 1;
        }
    }
    Ok(updated)
}

/// The snapshot a task linked to `work_id` holds now.
async fn current_snapshot(store: &Arc<Store>, work_id: &str) -> Result<Snapshot, TraconError> {
    let store = store.clone();
    let work_id = work_id.to_string();
    tokio::task::spawn_blocking(move || store.snapshot_of(&work_id))
        .await
        .map_err(local)?
        .map_err(local)
}
