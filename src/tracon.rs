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
//! - In plugin mode a background task follows `events/subscribe` for the
//!   items Workboard created ([`follow`]), so a badge moves within seconds;
//!   its cursor is kept in the database, so a restart carries on without a
//!   gap. While it is live, a refresh reads only the items linked by id.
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
            // events/subscribe waits up to 45 s.
            .timeout(std::time::Duration::from_secs(90))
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
        Some(-32602) if e["data"]["reason"] == "cursor_expired" => {
            fail("tracon_cursor_expired", message)
        }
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
        let task = match store.link_tracon(&task.id, &work_id, true, &snapshot, &now()) {
            Ok(task) => task,
            // The event follower saw the new item first and linked it by
            // its origin_ref.
            Err(StoreError::Invalid(m)) => {
                let linked = store.task(&task.id)?;
                if linked.tracon.as_ref().map(|t| t.work_id.as_str()) != Some(work_id.as_str()) {
                    return Err(StoreError::Invalid(m).into());
                }
                linked
            }
            Err(e) => return Err(e.into()),
        };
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
    let live = {
        let store = store.clone();
        tokio::task::spawn_blocking(move || store.following_live())
            .await
            .unwrap_or(false)
    };
    // Events bring the items this plugin created while following is live.
    let outcome = refresh_links(&store, node, !live).await;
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

async fn refresh_links(
    store: &Arc<Store>,
    node: &Node,
    created_too: bool,
) -> Result<usize, TraconError> {
    let mut links = {
        let store = store.clone();
        tokio::task::spawn_blocking(move || store.tracon_links())
            .await
            .map_err(local)?
            .map_err(local)?
    };
    if !created_too {
        links.retain(|(_, _, created)| !created);
    }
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

/// How long a call that returned nothing new waits before the next, when
/// the node answered sooner than it said it would wait.
const QUIET_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);
/// The longest wait between retries after a failure.
const MAX_BACKOFF: std::time::Duration = std::time::Duration::from_secs(60);
/// How long to wait before asking again a node that refused the method.
const REFUSED_PAUSE: std::time::Duration = std::time::Duration::from_secs(600);

async fn store_job<T: Send + 'static>(
    store: &Arc<Store>,
    job: impl FnOnce(&Store) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, TraconError> {
    let store = store.clone();
    tokio::task::spawn_blocking(move || job(&store))
        .await
        .map_err(local)?
        .map_err(local)
}

/// Follow `events/subscribe` for the items this plugin created, for as long
/// as the process runs. Transport errors back off from 1 s, doubling to
/// 60 s; a node that refuses the method leaves the board on refreshes and
/// is asked again every ten minutes. Each state is on the board.
pub async fn follow(store: Arc<Store>, node: Node) {
    let mut backoff = std::time::Duration::from_secs(1);
    loop {
        let err = match follow_once(&store, &node, &mut backoff).await {
            Ok(()) => continue,
            Err(err) => err,
        };
        eprintln!(
            "workboard: following Tracon's events stopped ({}): {}",
            err.code, err.message
        );
        let refused = ["tracon_unsupported", "tracon_refused"].contains(&err.code);
        let state = if refused { "unsupported" } else { "retrying" };
        let message = err.message.clone();
        let _ = store_job(&store, move |s| s.set_following(state, Some(&message))).await;
        if refused {
            tokio::time::sleep(REFUSED_PAUSE).await;
        } else {
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }
}

async fn subscribe(
    node: &Node,
    cursor: Option<&str>,
    wait_secs: u64,
) -> Result<Value, TraconError> {
    node.call(
        "events/subscribe",
        json!({ "topics": ["work"], "cursor": cursor, "wait_secs": wait_secs }),
    )
    .await
}

/// One run: resync when there is no cursor, then follow until something
/// fails. Returns `Ok` to start over (an expired cursor).
async fn follow_once(
    store: &Arc<Store>,
    node: &Node,
    backoff: &mut std::time::Duration,
) -> Result<(), TraconError> {
    let mut cursor = store_job(store, |s| s.events_cursor()).await?;
    if cursor.is_none() {
        // Take a cursor first, then resync: a change in between arrives as
        // an event rather than falling in the gap.
        let first = subscribe(node, None, 0).await?;
        let from = first["cursor"].as_str().map(str::to_owned).ok_or_else(|| {
            fail(
                "tracon_invalid_response",
                "Tracon's events/subscribe gave no cursor.",
            )
        })?;
        refresh_links(store, node, true).await?;
        let saved = from.clone();
        store_job(store, move |s| s.set_events_cursor(Some(&saved))).await?;
        cursor = Some(from);
    }
    store_job(store, |s| s.set_following("live", None)).await?;
    loop {
        let asked = std::time::Instant::now();
        let answer = match subscribe(node, cursor.as_deref(), 45).await {
            Ok(answer) => answer,
            Err(e) if e.code == "tracon_cursor_expired" => {
                eprintln!("workboard: Tracon's event cursor expired; resyncing");
                store_job(store, |s| s.set_events_cursor(None)).await?;
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        *backoff = std::time::Duration::from_secs(1);
        let events = answer["events"].as_array().cloned().unwrap_or_default();
        for event in &events {
            apply_event(store, event).await?;
        }
        if let Some(next) = answer["cursor"].as_str().map(str::to_owned)
            && cursor.as_deref() != Some(next.as_str())
        {
            let saved = next.clone();
            store_job(store, move |s| s.set_events_cursor(Some(&saved))).await?;
            cursor = Some(next);
        }
        if events.is_empty() && asked.elapsed() < QUIET_PAUSE {
            tokio::time::sleep(QUIET_PAUSE).await;
        }
    }
}

/// One event: replace the linked task's snapshot. A deleted item keeps its
/// link, marked deleted. An item whose `origin.ref` names a task that has no
/// item yet (a start stopped between creating and linking) is linked to it.
async fn apply_event(store: &Arc<Store>, event: &Value) -> Result<(), TraconError> {
    let Some(work_id) = event["id"].as_str().map(str::to_owned) else {
        return Ok(());
    };
    let at = now();
    if event["kind"] == "deleted" || event["item"].is_null() {
        return store_job(store, move |s| {
            if let Some(_task) = s.task_of_work(&work_id)? {
                let last = s.snapshot_of(&work_id)?;
                s.update_snapshot(&work_id, &last.deleted(), &at)?;
            }
            Ok(())
        })
        .await;
    }
    let item = event["item"].clone();
    let snapshot = Snapshot::from_item(&item, None);
    let origin_ref = item["origin"]["ref"].as_str().map(str::to_owned);
    store_job(store, move |s| {
        if s.update_snapshot(&work_id, &snapshot, &at)? {
            return Ok(());
        }
        if let Some(task_id) = origin_ref
            && let Ok(task) = s.task(&task_id)
            && task.tracon.is_none()
        {
            match s.link_tracon(&task_id, &work_id, true, &snapshot, &at) {
                Ok(_) | Err(StoreError::Invalid(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })
    .await
}
