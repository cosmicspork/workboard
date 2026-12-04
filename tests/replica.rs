//! Tracon's replicated data (`replica = "snapshot"`): the owner's `export`
//! copies the board for the channel's other nodes, which serve it with
//! `serve --read-only`. A read copy answers reads as the owner would,
//! refuses every write, and never writes to its directory or calls the node
//! in the background.

mod support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{BIN, Feed, Items, Plugin, SITE};
use workboard::{contract, ops, store::SCHEMA};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// `workboard export` as the node runs it: an empty environment but for
/// `TRACON_CONTRACT`, in the data directory. Its exit status and stdout.
fn export(exec: &Path, data: &Path, out: &Path) -> (std::process::ExitStatus, String, String) {
    std::fs::create_dir_all(data).unwrap();
    let output = std::process::Command::new(exec)
        .env_clear()
        .env("TRACON_CONTRACT", "1")
        .current_dir(data)
        .arg("export")
        .arg("--data")
        .arg(data)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap();
    (
        output.status,
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// The schema an export printed, read as the node reads it: the last
/// non-empty line, `{"schema": N}`.
fn schema_of(stdout: &str) -> u32 {
    let last = stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap();
    let said: Value = serde_json::from_str(last.trim()).unwrap();
    assert_eq!(said.as_object().unwrap().len(), 1, "{last}");
    said["schema"].as_u64().unwrap() as u32
}

/// Every file under `dir` with its bytes, and every directory: what a read
/// copy must leave as it found it.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            out.insert(path.clone(), None);
            out.extend(tree(&path));
        } else {
            out.insert(path.clone(), Some(std::fs::read(&path).unwrap()));
        }
    }
    out
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Make `dir` and its files read-only, as no node promises but a read copy
/// must cope with: a write attempted there fails instead of passing quietly.
fn lock_down(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
}

/// Undo [`lock_down`], so the temporary directory can be removed.
fn unlock(dir: &Path) {
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

/// What the owner's board held when it was exported.
struct Owned {
    board: Value,
    task: Value,
    project: Value,
}

/// An owner with a project and a task in it, exported into `out` while it
/// runs, then stopped.
async fn owner_exported(dir: &Path, out: &Path) -> Owned {
    let plugin = Plugin::start(
        dir,
        Some(&format!(
            "jira_site = \"{SITE}\"\njira_profile = \"work\"\n"
        )),
    )
    .await;
    let (status, project) = plugin
        .api(
            "POST",
            "/api/projects",
            &json!({ "name": "Rollout", "jira_keys": ["ABC"] }).to_string(),
        )
        .await;
    assert_eq!(status, 201, "{project}");
    let (status, task) = plugin
        .api(
            "POST",
            "/api/tasks",
            &json!({ "title": "Draft the plan", "next_action": "Call Sam",
                     "tags": ["person:sam"], "project_id": project["id"] })
            .to_string(),
        )
        .await;
    assert_eq!(status, 201, "{task}");
    let (status, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(status, 200, "{board}");

    // While serve runs, as the owner exports a few seconds after a write.
    let (status, stdout, stderr) = export(Path::new(BIN), &plugin.data, out);
    assert!(status.success(), "export failed: {stderr}");
    assert_eq!(schema_of(&stdout), SCHEMA);
    drop(plugin);
    Owned {
        board,
        task,
        project,
    }
}

#[tokio::test]
async fn an_export_serves_read_only_as_the_same_board() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let owned = owner_exported(dir.path(), &out).await;

    // The database alone, in rollback-journal mode, and the instance's
    // settings; no sidecar a read-only open would need.
    assert_eq!(names(&out), ["plugin.toml", "workboard.sqlite3"]);
    let db = std::fs::read(out.join("workboard.sqlite3")).unwrap();
    assert_eq!(&db[..16], b"SQLite format 3\0");
    assert_eq!((db[18], db[19]), (1, 1), "not in rollback-journal mode");
    assert!((db.len() as u64) < workboard::replica::MAX_BYTES);
    let settings: toml::Table =
        toml::from_str(&std::fs::read_to_string(out.join("plugin.toml")).unwrap()).unwrap();
    assert_eq!(settings["jira_site"].as_str(), Some(SITE));
    assert_eq!(settings["jira_profile"].as_str(), Some("work"));
    for name in names(&out) {
        let mode = std::fs::metadata(out.join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the copy is private");
    }

    lock_down(&out);
    let before = tree(&out);
    let run = tempfile::tempdir().unwrap();
    let mut copy = Plugin::start_read_only(run.path(), &out, None).await;

    let (status, board) = copy.api("GET", "/api/board", "").await;
    assert_eq!(status, 200, "{board}");
    assert_eq!(board["read_only"], true);
    assert_eq!(owned.board["read_only"], false);
    assert_eq!(board["tasks"], owned.board["tasks"]);
    assert_eq!(board["projects"], owned.board["projects"]);
    assert_eq!(board["sync"], owned.board["sync"]);
    // As tools, too.
    let tool_board = copy.read("board", json!({})).await;
    assert_eq!(tool_board["tasks"], owned.board["tasks"]);
    let task = copy.read("task", json!({ "id": owned.task["id"] })).await;
    assert_eq!(task, owned.task);
    let projects = copy.read("projects", json!({})).await;
    assert_eq!(projects, json!([owned.project]));
    let (status, one) = copy
        .api(
            "GET",
            &format!("/api/tasks/{}", owned.task["id"].as_str().unwrap()),
            "",
        )
        .await;
    assert_eq!((status, &one), (200, &owned.task));

    drop(copy);
    assert_eq!(tree(&out), before, "the read copy changed");
    unlock(&out);
}

/// The arguments and HTTP target of write `op` against the copy's records.
fn write_call(op: &ops::Op, owned: &Owned) -> (Value, String) {
    let id = if op.path.starts_with("/api/projects/{id}") {
        owned.project["id"].clone()
    } else {
        owned.task["id"].clone()
    };
    let target = op.path.replace("{id}", id.as_str().unwrap());
    let mut args = json!({});
    if op.path.contains("{id}") {
        args["id"] = id;
    }
    (args, target)
}

#[tokio::test]
async fn a_read_copy_refuses_every_write() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let owned = owner_exported(dir.path(), &out).await;
    lock_down(&out);
    let before = tree(&out);

    // With the node's socket, as the manifest's node methods have it: the
    // Tracon writes must be refused here, not sent to the node.
    let run = tempfile::tempdir().unwrap();
    let node_socket = run.path().join("node.sock");
    let items = Items::default();
    let seen = support::fake_node(&node_socket, support::fake_tracon(items)).await;
    let mut copy = Plugin::start_read_only(run.path(), &out, Some(&node_socket)).await;

    let writes: Vec<&ops::Op> = ops::OPS.iter().filter(|op| op.write).collect();
    assert_eq!(writes.len(), 12);
    for op in writes {
        let (args, target) = write_call(op, &owned);
        // The page's API.
        let body = if op.method == "DELETE" {
            json!({ "version": 1 })
        } else {
            args.clone()
        };
        let (status, answer) = copy.api(op.method, &target, &body.to_string()).await;
        assert_eq!(status, 409, "{} {target}: {answer}", op.method);
        assert_eq!(answer["error"], "read_only", "{}: {answer}", op.name);
        assert!(
            answer["message"]
                .as_str()
                .unwrap()
                .contains("owns its data"),
            "{answer}"
        );
        // A tool call, even from an approved card.
        let answer = copy
            .tool_with("tools/call", op.name, args, Some("ap-1"), None)
            .await;
        assert_eq!(answer["result"]["isError"], true, "{}: {answer}", op.name);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        let error: Value = serde_json::from_str(text).unwrap();
        assert_eq!(error["error"], "read_only", "{}: {error}", op.name);
    }
    // The page's refreshes write the board's copy of Jira and of the linked
    // items, so they are writes too.
    for target in ["/api/jira/refresh", "/api/tracon/refresh"] {
        let (status, answer) = copy.api("POST", target, "{}").await;
        assert_eq!(status, 409, "{target}: {answer}");
        assert_eq!(answer["error"], "read_only", "{target}: {answer}");
    }

    // Reads still answer, and the board is as it was.
    let (status, board) = copy.api("GET", "/api/board", "").await;
    assert_eq!(status, 200);
    assert_eq!(board["tasks"], owned.board["tasks"]);
    assert_eq!(board["projects"], owned.board["projects"]);
    let (status, _) = copy.api("GET", "/api/tracon/changes", "").await;
    assert_eq!(status, 200);

    assert!(
        seen.requests().is_empty(),
        "a read copy called the node: {:?}",
        seen.requests()
    );
    drop(copy);
    assert_eq!(tree(&out), before, "the read copy changed");
    unlock(&out);
}

#[tokio::test]
async fn a_read_copy_runs_nothing_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    owner_exported(dir.path(), &out).await;
    let before = tree(&out);

    let run = tempfile::tempdir().unwrap();
    let node_socket = run.path().join("node.sock");
    let feed = Feed::default();
    feed.push("updated", "3f2a9100", Some(&json!({ "id": "3f2a9100" })));
    let seen = support::fake_node(
        &node_socket,
        support::fake_tracon_with(Items::default(), feed.clone()),
    )
    .await;
    let copy = Plugin::start_read_only(run.path(), &out, Some(&node_socket)).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (status, _) = copy.api("GET", "/api/board", "").await;
    assert_eq!(status, 200);
    assert!(
        seen.requests().is_empty(),
        "a read copy called the node: {:?}",
        seen.requests()
    );
    drop(copy);
    assert_eq!(tree(&out), before, "the read copy changed");

    // The owner, started the same way without --read-only, does follow:
    // what this test would have caught.
    let owner_run = tempfile::tempdir().unwrap();
    let owner_socket = owner_run.path().join("node.sock");
    let owner_seen = support::fake_node(
        &owner_socket,
        support::fake_tracon_with(Items::default(), feed),
    )
    .await;
    let owner = Plugin::start_on(
        Path::new(BIN),
        &owner_run.path().join("workboard.sock"),
        &dir.path().join("data"),
        false,
        Some(&owner_socket),
    )
    .await;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !owner_seen
        .requests()
        .iter()
        .any(|(_, r)| r["method"] == "events/subscribe")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the owner never followed"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(owner);
}

#[test]
fn an_export_of_no_data_is_an_empty_board_and_prints_its_schema_last() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let (status, stdout, stderr) = export(Path::new(BIN), &data, &out);
    assert!(status.success(), "{stderr}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert_eq!(schema_of(&stdout), SCHEMA);
    assert!(
        names(&data).is_empty(),
        "export wrote to the data directory"
    );
    assert_eq!(names(&out), ["workboard.sqlite3"]);

    let store = workboard::store::Store::open_read_only(&out, None).unwrap();
    let board = store.board("2026-12-05".into(), false).unwrap();
    assert!(board.tasks.is_empty() && board.projects.is_empty());

    // Into a directory that is not empty, it refuses rather than mixes.
    let (status, stdout, stderr) = export(Path::new(BIN), &data, &out);
    assert!(!status.success(), "{stdout}");
    assert!(stderr.contains("not empty"), "{stderr}");
}

#[test]
fn an_export_leaves_the_owners_following_behind() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let store = workboard::store::Store::open(&data, None).unwrap();
    store.set_events_cursor(Some("n.42")).unwrap();
    store.set_following("live", None).unwrap();
    drop(store);
    let out = dir.path().join("out");
    let (status, _, stderr) = export(Path::new(BIN), &data, &out);
    assert!(status.success(), "{stderr}");
    let copy = workboard::store::Store::open_read_only(&out, None).unwrap();
    assert_eq!(copy.events_cursor().unwrap(), None);
    assert_eq!(copy.tracon_sync().unwrap().following, None);
    // The owner's own data keeps both.
    let owner = workboard::store::Store::open(&data, None).unwrap();
    assert_eq!(owner.events_cursor().unwrap().as_deref(), Some("n.42"));
}

#[tokio::test]
async fn a_write_another_node_queued_records_when_it_was_made() {
    let dir = tempfile::tempdir().unwrap();
    let mut plugin = Plugin::start(dir.path(), None).await;
    let args = json!({ "title": "Made on bazzite" });
    // 2026-11-30T00:53:20Z, while the owner was away.
    let called_ms = 1_796_000_000_000;
    let context = contract::sign(
        &support::unsigned_forwarded_call(
            "task_create",
            &args,
            Some("ap-1"),
            None,
            "bazzite",
            called_ms,
        ),
        &support::key(),
    );
    let params = json!({ "name": "task_create", "arguments": args,
                         "_meta": { "tracon": context } });
    let (status, answer) = plugin.rpc("tools/call", params).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    let task = &answer["result"]["structuredContent"];
    assert_eq!(task["created_at"], "2026-11-30T00:53:20.000Z");
    assert_eq!(task["updated_at"], "2026-11-30T00:53:20.000Z");
}

#[test]
fn the_manifest_replicates_the_data_and_says_how_each_tool_is_answered() {
    let text = std::fs::read_to_string(Path::new(ROOT).join("tracon-plugin.toml")).unwrap();
    let manifest: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(manifest["replica"].as_str(), Some("snapshot"));
    assert_eq!(
        manifest["export"].as_array().unwrap(),
        &[
            toml::Value::from("bin/workboard"),
            toml::Value::from("export")
        ]
    );
    // What export prints, and what this build reads.
    assert_eq!(manifest["data_schema"].as_integer(), Some(SCHEMA as i64));
    // A plugin lent credentials is never replicated.
    assert!(!manifest.contains_key("credential"));
    for tool in manifest["tool"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let op = ops::find(name).unwrap();
        let replica = tool.get("replica").and_then(toml::Value::as_str);
        assert_eq!(replica, Some(op.replica.as_str()), "{name}");
        // A write is never answered from a read copy; a read always is.
        assert_eq!(op.write, op.replica != ops::Replica::Read, "{name}");
    }
}
