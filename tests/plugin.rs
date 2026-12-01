//! Plugin mode as a Tracon node drives it: the binary started with only the
//! contract's environment, MCP at `POST /`, and the API behind the signed
//! caller context.

mod support;

use std::sync::Arc;

use serde_json::{Value, json};
use support::{Plugin, http, key, unsigned};
use workboard::contract::{self, sign};

#[tokio::test]
async fn mcp_answers_initialize_and_lists_the_operation_table() {
    let dir = tempfile::tempdir().unwrap();
    let mut plugin = Plugin::start(dir.path(), None).await;
    let (status, init) = plugin
        .rpc("initialize", json!({ "protocolVersion": "2025-03-26" }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["capabilities"], json!({ "tools": {} }));
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    let (status, _) = plugin
        .post_json(
            "/",
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await
        .unwrap();
    assert_eq!(status, 202);
    let (status, ping) = plugin.rpc("ping", json!({})).await;
    assert_eq!((status, &ping["result"]), (200, &json!({})));
    let (status, tools) = plugin.rpc("tools/list", json!({})).await;
    assert_eq!(status, 200);
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    let ops: Vec<&str> = workboard::ops::OPS.iter().map(|op| op.name).collect();
    assert_eq!(names, ops);
    let (_, call) = plugin.rpc("tools/call", json!({ "name": "x" })).await;
    assert!(call["error"].is_object());
    // The node serves the SPA; this process does not.
    let (status, _) = http(&plugin.socket, "GET", "/", &[], b"").await.unwrap();
    assert_eq!(status, 405);
    let (status, _) = http(&plugin.socket, "GET", "/index.html", &[], b"")
        .await
        .unwrap();
    assert_eq!(status, 404);
    // The database sits in the data directory under the standalone file name.
    assert!(plugin.data.join("workboard.sqlite3").is_file());
}

#[tokio::test]
async fn a_signed_operator_request_is_served() {
    let dir = tempfile::tempdir().unwrap();
    let plugin = Plugin::start(dir.path(), None).await;
    assert_eq!(plugin.task_count().await, 0);
    let (status, task) = plugin
        .api("POST", "/api/tasks", r#"{"title":"From Tracon"}"#)
        .await;
    assert_eq!(status, 201, "{task}");
    assert_eq!(task["title"], "From Tracon");
    let id = task["id"].as_str().unwrap();
    let (status, read) = plugin.api("GET", &format!("/api/tasks/{id}"), "").await;
    assert_eq!((status, &read["id"]), (200, &task["id"]));
    let (status, missing) = plugin.api("GET", "/api/nothing", "").await;
    assert_eq!((status, &missing["error"]), (404, &json!("not_found")));
    assert_eq!(plugin.task_count().await, 1);
}

#[tokio::test]
async fn refused_requests_are_401_and_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let plugin = Plugin::start(dir.path(), None).await;
    let body = r#"{"title":"Refused"}"#;
    let signed = |ctx: Value| sign(&ctx, &key());
    let good = || unsigned("POST", "/api/tasks", body.as_bytes());

    let mut cases: Vec<(&str, &str, &str, Value)> = Vec::new();
    cases.push(("no context", "/api/tasks", body, Value::Null));
    let mut bad_signature = signed(good());
    bad_signature["channel"] = json!("personal");
    cases.push(("bad signature", "/api/tasks", body, bad_signature));
    let other_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    cases.push(("other key", "/api/tasks", body, sign(&good(), &other_key)));
    let mut instance = good();
    instance["instance"] = json!(contract::instance_of("another-token"));
    cases.push(("wrong instance", "/api/tasks", body, signed(instance)));
    let mut plugin_name = good();
    plugin_name["plugin"] = json!("jira-review");
    cases.push(("wrong plugin", "/api/tasks", body, signed(plugin_name)));
    let mut tool = good();
    tool["tool"] = json!("search");
    cases.push(("wrong tool", "/api/tasks", body, signed(tool)));
    cases.push((
        "body not the one signed",
        "/api/tasks",
        r#"{"title":"Swapped"}"#,
        signed(good()),
    ));
    cases.push((
        "path not the one signed",
        "/api/tasks?x=1",
        body,
        signed(good()),
    ));
    let put = unsigned("PUT", "/api/tasks", body.as_bytes());
    cases.push(("method not the one signed", "/api/tasks", body, signed(put)));
    let mut agent = good();
    agent["caller"] = json!({ "kind": "agent", "session": "s-1", "harness": "claude" });
    cases.push(("agent caller", "/api/tasks", body, signed(agent)));
    let mut expired = good();
    let past = support::now_ms() - 120_000;
    expired["issued_ms"] = json!(past);
    expired["expires_ms"] = json!(past + 30_000);
    cases.push(("expired", "/api/tasks", body, signed(expired)));
    let mut long = good();
    long["expires_ms"] = json!(long["issued_ms"].as_i64().unwrap() + 120_000);
    cases.push(("window too long", "/api/tasks", body, signed(long)));

    for (name, target, sent, context) in cases {
        let (status, answer) = plugin.api_with("POST", target, sent, &context).await;
        assert_eq!(status, 401, "{name}: {answer}");
        assert_eq!(answer["error"], "unauthorized", "{name}");
    }
    assert_eq!(plugin.task_count().await, 0);

    // A replayed context is refused even though it was good the first time.
    let once = signed(good());
    let (status, _) = plugin.api_with("POST", "/api/tasks", body, &once).await;
    assert_eq!(status, 201);
    let (status, answer) = plugin.api_with("POST", "/api/tasks", body, &once).await;
    assert_eq!(status, 401, "{answer}");
    assert_eq!(plugin.task_count().await, 1);

    // Reads are gated too.
    let (status, _) = plugin.api_with("GET", "/api/board", "", &Value::Null).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn refresh_without_a_jira_site_names_plugin_toml() {
    let dir = tempfile::tempdir().unwrap();
    let plugin = Plugin::start(dir.path(), None).await;
    let (status, answer) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(answer["error"], "jira_site_missing");
    let toml = plugin.data.join("plugin.toml");
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .contains(&toml.display().to_string()),
        "{answer}"
    );
    let (status, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(status, 200);
    assert_eq!(board["sync"]["error_code"], Value::Null);
}

#[tokio::test]
async fn refresh_calls_jira_review_through_the_node_socket() {
    let dir = tempfile::tempdir().unwrap();
    let node_socket = dir.path().join("node.sock");
    let seen = support::fake_node(&node_socket, support::two_pages()).await;
    let config = "jira_site = \"https://example.atlassian.net\"\n";
    let plugin = Plugin::start_with_node(dir.path(), Some(config), &node_socket).await;
    let (status, sync) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 200, "{sync}");
    assert_eq!(sync["issue_count"], 2);
    let requests: Vec<_> = seen
        .requests()
        .into_iter()
        .filter(|(_, r)| r["method"] == "tools/call")
        .collect();
    assert_eq!(requests.len(), 2);
    for (bearer, request) in &requests {
        // The token the node started the plugin with.
        assert_eq!(bearer.as_deref(), Some(support::TOKEN));
        assert_eq!(request["method"], "tools/call");
        assert_eq!(request["params"]["name"], "jira-review__search");
        // No profile configured: the node lends the bare `jira` binding.
        assert!(request["params"]["arguments"].get("profile").is_none());
    }
    let (_, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(
        board["tasks"][0]["jira"]["url"],
        "https://example.atlassian.net/browse/ABC-2"
    );
}

#[tokio::test]
async fn refresh_passes_the_configured_profile() {
    let dir = tempfile::tempdir().unwrap();
    let node_socket = dir.path().join("node.sock");
    let seen = support::fake_node(&node_socket, support::two_pages()).await;
    let config = "jira_site = \"https://example.atlassian.net\"\njira_profile = \"client-x\"\n";
    let plugin = Plugin::start_with_node(dir.path(), Some(config), &node_socket).await;
    let (status, sync) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 200, "{sync}");
    for (_, request) in seen.requests() {
        if request["method"] != "tools/call" {
            continue;
        }
        assert_eq!(request["params"]["arguments"]["profile"], "client-x");
    }
}

#[tokio::test]
async fn a_refused_refresh_keeps_the_board_and_records_the_code() {
    let dir = tempfile::tempdir().unwrap();
    let node_socket = dir.path().join("node.sock");
    support::fake_node(
        &node_socket,
        Arc::new(|request: &Value| {
            (
                200,
                json!({ "jsonrpc": "2.0", "id": request["id"],
                        "error": { "code": -32003, "data": { "decision": "asked" },
                                   "message": "jira-review__search would be put to the operator" } }),
            )
        }),
    )
    .await;
    let config = "jira_site = \"https://example.atlassian.net\"\n";
    let plugin = Plugin::start_with_node(dir.path(), Some(config), &node_socket).await;
    let (status, answer) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 502, "{answer}");
    assert_eq!(answer["error"], "jira_refused");
    let (_, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(board["sync"]["error_code"], "jira_refused");
}

#[tokio::test]
async fn without_a_node_socket_refresh_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let config = "jira_site = \"https://example.atlassian.net\"\n";
    let plugin = Plugin::start(dir.path(), Some(config)).await;
    let (status, answer) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 502, "{answer}");
    assert_eq!(answer["error"], "tracon_unsupported");
}

#[tokio::test]
async fn start_is_refused_without_the_contract_environment() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let out = tokio::process::Command::new(support::BIN)
        .env_clear()
        .env("TRACON_NODE_KEY", support::node_key())
        .args(["serve", "--socket"])
        .arg(&socket)
        .arg("--data")
        .arg(dir.path().join("d"))
        .output()
        .await
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("TRACON_PLUGIN_TOKEN"));
    assert!(!socket.exists());

    let mut cmd = support::command(
        std::path::Path::new(support::BIN),
        &socket,
        &dir.path().join("d"),
    );
    std::fs::create_dir_all(dir.path().join("d")).unwrap();
    std::fs::write(
        dir.path().join("d/plugin.toml"),
        "jira_site = \"http://insecure\"\n",
    )
    .unwrap();
    let out = cmd.output().await.unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("plugin.toml"));
}

#[tokio::test]
async fn a_non_socket_is_not_replaced_and_sigterm_removes_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, "keep").unwrap();
    let out = support::command(
        std::path::Path::new(support::BIN),
        &blocker,
        &dir.path().join("d"),
    )
    .output()
    .await
    .unwrap();
    assert!(!out.status.success());
    assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "keep");

    let mut plugin = Plugin::start(dir.path(), None).await;
    let pid = plugin.child.id().unwrap();
    let killed = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let status = tokio::time::timeout(std::time::Duration::from_secs(10), plugin.child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
    assert!(!plugin.socket.exists());
}

const JIRA: &str = "jira_site = \"https://example.atlassian.net\"\n";
const REPO: &str = "git@github.com:org/feeds.git";

/// A plugin on a fake Tracon node, with ABC-2 imported from Jira and a
/// project "Feeds" (repository `REPO`) chosen for it.
async fn on_tracon(dir: &std::path::Path) -> (Plugin, support::NodeSeen, support::Items, Value) {
    // A node without events/subscribe: linked items follow by refresh.
    let feed = support::Feed::default();
    feed.refuse
        .store(true, std::sync::atomic::Ordering::Release);
    on_tracon_with(dir, feed).await
}

/// As [`on_tracon`], with `feed` behind the node's `events/subscribe`.
async fn on_tracon_with(
    dir: &std::path::Path,
    feed: support::Feed,
) -> (Plugin, support::NodeSeen, support::Items, Value) {
    let node_socket = dir.join("node.sock");
    let items = support::Items::default();
    let seen =
        support::fake_node(&node_socket, support::fake_tracon_with(items.clone(), feed)).await;
    let plugin = Plugin::start_with_node(dir, Some(JIRA), &node_socket).await;
    let (status, _) = plugin.api("POST", "/api/jira/refresh", "{}").await;
    assert_eq!(status, 200);
    let (_, project) = plugin
        .api("POST", "/api/projects", r#"{"name":"Feeds"}"#)
        .await;
    let pid = project["id"].as_str().unwrap();
    let body = json!({ "version": 1, "repo_remote": REPO }).to_string();
    let (status, saved) = plugin
        .api("PUT", &format!("/api/projects/{pid}/repo"), &body)
        .await;
    assert_eq!(status, 200, "{saved}");
    let (_, board) = plugin.api("GET", "/api/board", "").await;
    let task = board["tasks"][0].clone();
    let body =
        json!({ "items": [{ "id": task["id"], "version": task["version"] }], "project_id": pid });
    let (status, _) = plugin
        .api("POST", "/api/tasks/project", &body.to_string())
        .await;
    assert_eq!(status, 200);
    let (_, task) = plugin
        .api(
            "GET",
            &format!("/api/tasks/{}", task["id"].as_str().unwrap()),
            "",
        )
        .await;
    (plugin, seen, items, task)
}

fn calls(seen: &support::NodeSeen, method: &str) -> Vec<Value> {
    seen.requests()
        .into_iter()
        .filter(|(_, r)| r["method"] == method)
        .map(|(_, r)| r["params"].clone())
        .collect()
}

#[tokio::test]
async fn start_in_tracon_creates_one_item_and_follows_its_stage() {
    let dir = tempfile::tempdir().unwrap();
    let (plugin, seen, items, task) = on_tracon(dir.path()).await;
    let id = task["id"].as_str().unwrap();
    let (_, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(board["tracon"]["available"], true);

    let (status, started) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/start"), "{}")
        .await;
    assert_eq!(status, 200, "{started}");
    let link = &started["tracon"];
    assert_eq!(link["stage"], "ready");
    assert_eq!(link["created"], true);
    assert_eq!(
        started["version"], task["version"],
        "the task's own fields are untouched"
    );
    let work_id = link["work_id"].as_str().unwrap().to_string();

    // The description was read through jira-review, read-only.
    let issue = calls(&seen, "tools/call")
        .into_iter()
        .find(|p| p["name"] == "jira-review__issue")
        .unwrap();
    assert_eq!(issue["arguments"], json!({ "key": "ABC-2" }));
    let created = calls(&seen, "work/create");
    assert_eq!(created.len(), 1);
    let create = &created[0];
    assert_eq!(create["title"], "ABC-2: A summary");
    assert_eq!(create["project"], REPO);
    assert_eq!(create["origin_ref"], id);
    assert!(create.get("origin_plugin").is_none());
    let body = create["body"].as_str().unwrap();
    assert!(
        body.contains("[ABC-2](https://example.atlassian.net/browse/ABC-2)"),
        "{body}"
    );
    assert!(body.contains("Rotate the SIS feed credentials."), "{body}");

    // Starting twice is refused: the task already has an item.
    let (status, again) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/start"), "{}")
        .await;
    assert_eq!(status, 400, "{again}");
    assert!(again["message"].as_str().unwrap().contains(&work_id));
    assert_eq!(calls(&seen, "work/create").len(), 1);

    // Claim (planning, then executing), publish, merge: each shows after a refresh.
    let step = async |change: &dyn Fn(&mut Value), stage: &str| {
        change(items.lock().unwrap().get_mut(&work_id).unwrap());
        let (status, sync) = plugin.api("POST", "/api/tracon/refresh", "{}").await;
        assert_eq!(status, 200, "{sync}");
        assert_eq!(sync["error_code"], Value::Null, "{sync}");
        let (_, task) = plugin.api("GET", &format!("/api/tasks/{id}"), "").await;
        assert_eq!(task["tracon"]["stage"], stage, "{task}");
        task
    };
    step(
        &|i| {
            i["state"] = json!("in_session");
            i["holder"] = json!("s-1");
            i["sessions"] = json!([{ "id": "s-1", "phase": "plan", "state": "running" }]);
        },
        "planning",
    )
    .await;
    step(
        &|i| {
            i["holder"] = json!("s-2");
            i["sessions"] =
                json!([{ "id": "s-1", "phase": "plan" }, { "id": "s-2", "phase": "execute" }]);
        },
        "executing",
    )
    .await;
    let task = step(
        &|i| {
            i["change"] =
                json!({ "url": "https://github.com/org/feeds/pull/7", "state": "published" });
        },
        "published",
    )
    .await;
    assert_eq!(
        task["tracon"]["change_url"],
        "https://github.com/org/feeds/pull/7"
    );
    step(
        &|i| {
            i["state"] = json!("closed");
            i["holder"] = Value::Null;
            i["change"]["state"] = json!("merged");
        },
        "merged",
    )
    .await;
    // Task state is never changed automatically.
    let (_, task) = plugin.api("GET", &format!("/api/tasks/{id}"), "").await;
    assert_eq!(task["state"], "inbox");
    let (_, board) = plugin.api("GET", "/api/board?tracon=merged_open", "").await;
    assert_eq!(board["tasks"].as_array().unwrap().len(), 1);

    // Unlinking clears only Workboard's link; the item is left alone.
    let body = json!({ "work_id": work_id }).to_string();
    let (status, unlinked) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/unlink"), &body)
        .await;
    assert_eq!(status, 200, "{unlinked}");
    assert_eq!(unlinked["tracon"], Value::Null);
    assert!(items.lock().unwrap().contains_key(&work_id));
    let (_, board) = plugin.api("GET", "/api/board?tracon=linked", "").await;
    assert!(board["tasks"].as_array().unwrap().is_empty());

    // Nothing anywhere wrote to Jira.
    for params in calls(&seen, "tools/call") {
        assert!(
            ["jira-review__search", "jira-review__issue"]
                .contains(&params["name"].as_str().unwrap()),
            "{params}"
        );
    }
}

#[tokio::test]
async fn linking_an_existing_item_checks_it_and_a_deleted_item_keeps_its_link() {
    let dir = tempfile::tempdir().unwrap();
    let (plugin, seen, items, task) = on_tracon(dir.path()).await;
    let id = task["id"].as_str().unwrap();
    let link = |work_id: &str| json!({ "work_id": work_id }).to_string();

    let (status, missing) = plugin
        .api(
            "POST",
            &format!("/api/tasks/{id}/tracon/link"),
            &link("abcdef"),
        )
        .await;
    assert_eq!(status, 404, "{missing}");
    assert_eq!(missing["error"], "tracon_not_found");

    // An item an operator made, found by a prefix of its id.
    items.lock().unwrap().insert(
        "77aa00bbcc".into(),
        json!({ "id": "77aa00bbcc", "title": "Made by hand", "state": "blocked", "holder": null }),
    );
    let (status, linked) = plugin
        .api(
            "POST",
            &format!("/api/tasks/{id}/tracon/link"),
            &link("77aa00"),
        )
        .await;
    assert_eq!(status, 200, "{linked}");
    assert_eq!(linked["tracon"]["work_id"], "77aa00bbcc");
    assert_eq!(linked["tracon"]["created"], false);
    assert_eq!(linked["tracon"]["stage"], "blocked");

    // Another task can't take the same item.
    let (_, other) = plugin
        .api("POST", "/api/tasks", r#"{"title":"Other"}"#)
        .await;
    let other_id = other["id"].as_str().unwrap();
    let (status, taken) = plugin
        .api(
            "POST",
            &format!("/api/tasks/{other_id}/tracon/link"),
            &link("77aa00bbcc"),
        )
        .await;
    assert_eq!(status, 400, "{taken}");

    // An item this plugin didn't create is refreshed with work/show, not
    // work/list; one Tracon no longer has stays linked, marked deleted.
    items.lock().unwrap().clear();
    let before = calls(&seen, "work/list").len();
    let (status, _) = plugin.api("POST", "/api/tracon/refresh", "{}").await;
    assert_eq!(status, 200);
    assert_eq!(calls(&seen, "work/list").len(), before);
    let (_, task) = plugin.api("GET", &format!("/api/tasks/{id}"), "").await;
    assert_eq!(task["tracon"]["stage"], "deleted");
    assert_eq!(task["tracon"]["title"], "Made by hand");
}

#[tokio::test]
async fn an_agent_starts_a_task_in_tracon_only_on_an_approved_card() {
    let dir = tempfile::tempdir().unwrap();
    let (mut plugin, seen, _items, task) = on_tracon(dir.path()).await;
    let args = json!({ "id": task["id"] });
    let preview = plugin
        .tool_with(
            "tracon/preview",
            "task_tracon_start",
            args.clone(),
            None,
            None,
        )
        .await;
    let shown = &preview["result"];
    assert_eq!(
        shown["summary"], "start ABC-2 “A summary” in Tracon",
        "{preview}"
    );
    let body = shown["body"].as_str().unwrap();
    assert!(body.contains(REPO), "{body}");
    assert!(body.contains("ABC-2: A summary"), "{body}");
    let token = shown["token"].as_str().unwrap().to_string();
    assert!(
        calls(&seen, "work/create").is_empty(),
        "a preview creates nothing"
    );

    let refused = plugin
        .tool_with("tools/call", "task_tracon_start", args.clone(), None, None)
        .await;
    assert!(refused["error"].is_object(), "{refused}");
    assert!(calls(&seen, "work/create").is_empty());

    let answer = plugin
        .tool_with(
            "tools/call",
            "task_tracon_start",
            args.clone(),
            Some("ap-1"),
            Some(&token),
        )
        .await;
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(calls(&seen, "work/create").len(), 1);
    // The same card again finds the task linked since: stale, nothing created.
    let again = plugin
        .tool_with(
            "tools/call",
            "task_tracon_start",
            args,
            Some("ap-2"),
            Some(&token),
        )
        .await;
    assert_eq!(again["error"]["data"]["stale"], true, "{again}");
    assert_eq!(calls(&seen, "work/create").len(), 1);
}

#[tokio::test]
async fn without_a_node_socket_the_tracon_routes_say_so() {
    let dir = tempfile::tempdir().unwrap();
    let plugin = Plugin::start(dir.path(), None).await;
    let (_, board) = plugin.api("GET", "/api/board", "").await;
    assert_eq!(board["tracon"]["available"], false);
    let (_, task) = plugin
        .api("POST", "/api/tasks", r#"{"title":"Local"}"#)
        .await;
    let id = task["id"].as_str().unwrap();
    let body = json!({ "repo_remote": REPO }).to_string();
    let (status, answer) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/start"), &body)
        .await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(answer["error"], "tracon_needs_plugin_mode");
}

/// Poll `GET target` until `check` holds on the answer, for up to 10 s.
async fn eventually(plugin: &Plugin, target: &str, check: impl Fn(&Value) -> bool) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let (_, answer) = plugin.api("GET", target, "").await;
        if check(&answer) {
            return answer;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{target} never matched: {answer}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

fn change(items: &support::Items, feed: &support::Feed, work_id: &str, edit: impl Fn(&mut Value)) {
    let mut items = items.lock().unwrap();
    let item = items.get_mut(work_id).unwrap();
    edit(item);
    feed.push("updated", work_id, Some(item));
}

async fn live(plugin: &Plugin) {
    eventually(plugin, "/api/board", |b| b["tracon"]["following"] == "live").await;
}

#[tokio::test]
async fn linked_items_follow_events_live_and_resume_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let feed = support::Feed::default();
    let (plugin, seen, items, task) = on_tracon_with(dir.path(), feed.clone()).await;
    live(&plugin).await;
    let id = task["id"].as_str().unwrap().to_string();
    let (_, started) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/start"), "{}")
        .await;
    let work_id = started["tracon"]["work_id"].as_str().unwrap().to_string();
    let (_, before) = plugin.api("GET", "/api/tracon/changes", "").await;
    assert_eq!(before["following"], "live");
    let lists = calls(&seen, "work/list").len();

    // A session claims it: the badge moves with no refresh.
    change(&items, &feed, &work_id, |i| {
        i["state"] = json!("in_session");
        i["holder"] = json!("s-1");
        i["sessions"] = json!([{ "id": "s-1", "phase": "plan" }]);
    });
    let target = format!("/api/tasks/{id}");
    eventually(&plugin, &target, |t| t["tracon"]["stage"] == "planning").await;
    let (_, after) = plugin.api("GET", "/api/tracon/changes", "").await;
    assert!(
        after["version"].as_u64() > before["version"].as_u64(),
        "{before} {after}"
    );
    // Created items come by event, not work/list.
    let (status, _) = plugin.api("POST", "/api/tracon/refresh", "{}").await;
    assert_eq!(status, 200);
    assert_eq!(calls(&seen, "work/list").len(), lists);

    // Stopped mid-stream: what happens meanwhile arrives after the restart.
    let mut plugin = plugin;
    plugin.child.kill().await.unwrap();
    let subscribed = calls(&seen, "events/subscribe").len();
    change(&items, &feed, &work_id, |i| {
        i["change"] = json!({ "url": "https://github.com/org/feeds/pull/7", "state": "published" });
    });
    change(&items, &feed, &work_id, |i| {
        i["state"] = json!("closed");
        i["holder"] = Value::Null;
        i["change"]["state"] = json!("merged");
    });
    let node_socket = dir.path().join("node.sock");
    let plugin = Plugin::start_with_node(dir.path(), Some(JIRA), &node_socket).await;
    eventually(&plugin, &target, |t| t["tracon"]["stage"] == "merged").await;
    let resumed = &calls(&seen, "events/subscribe")[subscribed];
    assert!(
        resumed["cursor"].is_string(),
        "resumed from its cursor: {resumed}"
    );

    // Deleted in Tracon: the link stays, marked so.
    items.lock().unwrap().remove(&work_id);
    feed.push("deleted", &work_id, None);
    let task = eventually(&plugin, &target, |t| t["tracon"]["stage"] == "deleted").await;
    assert_eq!(task["tracon"]["work_id"], work_id.as_str());
    assert_eq!(task["state"], "inbox", "task state is never changed");
}

#[tokio::test]
async fn an_expired_cursor_resyncs_and_carries_on() {
    let dir = tempfile::tempdir().unwrap();
    let feed = support::Feed::default();
    let (plugin, seen, items, task) = on_tracon_with(dir.path(), feed.clone()).await;
    live(&plugin).await;
    let id = task["id"].as_str().unwrap().to_string();
    let (_, started) = plugin
        .api("POST", &format!("/api/tasks/{id}/tracon/start"), "{}")
        .await;
    let work_id = started["tracon"]["work_id"].as_str().unwrap().to_string();
    let lists = calls(&seen, "work/list").len();

    // The node forgets the cursor, and the item moves meanwhile.
    *feed.expire.lock().unwrap() = Some(feed.cursor());
    items.lock().unwrap().get_mut(&work_id).unwrap()["change"] =
        json!({ "url": "https://github.com/org/feeds/pull/8", "state": "published" });
    let target = format!("/api/tasks/{id}");
    // The resync's work/list brings it, then events carry on.
    eventually(&plugin, &target, |t| t["tracon"]["stage"] == "published").await;
    assert!(calls(&seen, "work/list").len() > lists);
    *feed.expire.lock().unwrap() = None;
    live(&plugin).await;
    change(&items, &feed, &work_id, |i| {
        i["change"]["state"] = json!("merged")
    });
    eventually(&plugin, &target, |t| t["tracon"]["stage"] == "merged").await;
}

#[tokio::test]
async fn a_node_without_events_falls_back_to_refreshes_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (plugin, _seen, _items, _task) = on_tracon(dir.path()).await;
    let board = eventually(&plugin, "/api/board", |b| {
        b["tracon"]["following"] == "unsupported"
    })
    .await;
    assert!(
        board["tracon"]["follow_error"]
            .as_str()
            .unwrap()
            .contains("events/subscribe"),
        "{board}"
    );
    let (_, changes) = plugin.api("GET", "/api/tracon/changes", "").await;
    assert_eq!(changes["following"], "unsupported");
}
