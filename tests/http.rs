mod support;

use std::sync::{Arc, atomic::AtomicBool};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;
use workboard::{
    http::{self, App, JiraSite, Local},
    store::Store,
};

async fn request(
    port: u16,
    method: &str,
    host: &str,
    origin: Option<&str>,
    path: &str,
    body: &str,
) -> (u16, serde_json::Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let origin_header = origin
        .map(|value| format!("Origin: {value}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{origin_header}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    let response = std::str::from_utf8(&response).unwrap();
    let (headers, data) = response.split_once("\r\n\r\n").unwrap();
    let status = headers
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, serde_json::from_str(data).unwrap())
}

#[tokio::test]
async fn localhost_and_ipv4_are_independent_same_origin_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let site = Url::parse("https://example.atlassian.net").unwrap();
    let store = Arc::new(Store::init(dir.path(), &site).unwrap());
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = App {
        store,
        site: JiraSite::Configured(site),
        jira: workboard::jira::Source::Child {
            program: dir.path().join("no-jira-review"),
            profile: None,
        },
        refresh_in_progress: Arc::new(AtomicBool::new(false)),
        tracon: None,
    };
    let local = Local {
        origin: format!("http://127.0.0.1:{port}"),
    };
    let server = tokio::spawn(async move {
        axum::serve(listener, http::router(app, local))
            .await
            .unwrap();
    });
    let localhost = format!("localhost:{port}");
    let ipv4 = format!("127.0.0.1:{port}");
    let local_origin = format!("http://{localhost}");
    let ipv4_origin = format!("http://{ipv4}");
    let (status, board) = request(port, "GET", &localhost, None, "/api/board", "").await;
    assert_eq!(status, 200);
    assert_eq!(board["tasks"].as_array().unwrap().len(), 0);

    let (status, task) = request(
        port,
        "POST",
        &localhost,
        Some(&local_origin),
        "/api/tasks",
        r#"{"title":"Local task"}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(task["title"], "Local task");
    let (status, task) = request(
        port,
        "POST",
        &ipv4,
        Some(&ipv4_origin),
        "/api/tasks",
        r#"{"title":"IPv4 task"}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(task["title"], "IPv4 task");

    for (host, origin) in [
        (localhost.as_str(), ipv4_origin.as_str()),
        (ipv4.as_str(), local_origin.as_str()),
        ("evil.example:4510", local_origin.as_str()),
    ] {
        let (status, error) = request(
            port,
            "POST",
            host,
            Some(origin),
            "/api/tasks",
            r#"{"title":"Denied"}"#,
        )
        .await;
        assert_eq!(status, 403);
        assert_eq!(error["error"], "forbidden");
    }
    let (status, error) = request(
        port,
        "GET",
        &localhost,
        Some("https://foreign.example"),
        "/api/board",
        "",
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(error["error"], "forbidden");
    let (status, board) = request(port, "GET", &localhost, None, "/api/board", "").await;
    assert_eq!(status, 200);
    assert_eq!(board["tasks"].as_array().unwrap().len(), 2);

    let (status, project) = request(
        port,
        "POST",
        &localhost,
        Some(&local_origin),
        "/api/projects",
        r#"{"name":"Kubernetes","jira_keys":["app-264"]}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(project["jira_keys"][0], "APP-264");
    let project_id = project["id"].as_str().unwrap();
    let (status, _) = request(
        port,
        "POST",
        &localhost,
        None,
        "/api/projects",
        r#"{"name":"No origin"}"#,
    )
    .await;
    assert_eq!(status, 403);
    let items = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| serde_json::json!({"id": t["id"], "version": t["version"]}))
        .collect::<Vec<_>>();
    let (status, assigned) = request(
        port,
        "POST",
        &localhost,
        Some(&local_origin),
        "/api/tasks/project",
        &serde_json::json!({"items": items, "project_id": project_id}).to_string(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(assigned[0]["project_source"], "manual");
    let task = &assigned[0];
    let (status, tagged) = request(
        port,
        "PUT",
        &localhost,
        Some(&local_origin),
        &format!("/api/tasks/{}", task["id"].as_str().unwrap()),
        &serde_json::json!({
            "version": task["version"], "title_override": task["title_override"],
            "next_action": "", "notes": "", "state": "next", "today": false,
            "waiting_for": null, "review_on": null, "links": [],
            "project_id": project_id, "tags": ["person:sam"]
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(tagged["tags"][0], "person:sam");
    let (status, read) = request(
        port,
        "GET",
        &localhost,
        None,
        &format!("/api/tasks/{}", task["id"].as_str().unwrap()),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(read["version"], tagged["version"]);
    assert_eq!(read["tags"][0], "person:sam");
    let (status, error) = request(port, "GET", &localhost, None, "/api/tasks/missing", "").await;
    assert_eq!(status, 404);
    assert_eq!(error["error"], "not_found");
    let (status, error) = request(
        port,
        "DELETE",
        &localhost,
        Some(&local_origin),
        &format!("/api/projects/{project_id}"),
        r#"{"version":99}"#,
    )
    .await;
    assert_eq!(status, 409);
    assert_eq!(error["error"], "task_conflict");
    let (_, board) = request(port, "GET", &localhost, None, "/api/board", "").await;
    assert_eq!(board["projects"][0]["name"], "Kubernetes");
    server.abort();
}

/// `workboard serve` as a person runs it: a refresh starts the named
/// jira-review as `mcp` with the profile, and no Tracon is involved.
#[tokio::test]
async fn standalone_refresh_runs_jira_review_with_the_profile() {
    use tokio::io::AsyncBufReadExt;
    let dir = tempfile::tempdir().unwrap();
    let (program, log) = support::fake_jira_review(dir.path(), "pages");
    let mut child = tokio::process::Command::new(support::BIN)
        .arg("--data-dir")
        .arg(dir.path().join("data"))
        .args(["serve", "--port", "0", "--jira-site", support::SITE])
        .arg("--jira-review")
        .arg(&program)
        .args(["--jira-profile", "client-x"])
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let first = lines.next_line().await.unwrap().unwrap();
    let port: u16 = first.rsplit(':').next().unwrap().parse().unwrap();
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");
    let (status, sync) = request(
        port,
        "POST",
        &host,
        Some(&origin),
        "/api/jira/refresh",
        "{}",
    )
    .await;
    assert_eq!(status, 200, "{sync}");
    assert_eq!(sync["issue_count"], 2);
    assert_eq!(
        support::logged(&log)[0]["argv"],
        serde_json::json!(["--profile", "client-x", "mcp"])
    );
}

#[tokio::test]
async fn the_old_jira_channel_flag_is_gone_and_options_are_checked() {
    for args in [
        &["serve", "--jira-channel", "work"][..],
        &["serve", "--tracon-url", "http://127.0.0.1:7420"],
        &["serve", "--jira-profile", "two words"],
    ] {
        let out = tokio::process::Command::new(support::BIN)
            .args(["--jira-site", support::SITE])
            .args(args)
            .env("WORKBOARD_DATA_DIR", tempfile::tempdir().unwrap().path())
            .output()
            .await
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
    }
}

#[tokio::test]
async fn standalone_hides_tracon_and_refuses_its_routes_clearly() {
    let dir = tempfile::tempdir().unwrap();
    let site = Url::parse("https://example.atlassian.net").unwrap();
    let store = Arc::new(Store::init(dir.path(), &site).unwrap());
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = App {
        store,
        site: JiraSite::Configured(site),
        jira: workboard::jira::Source::Child {
            program: dir.path().join("no-jira-review"),
            profile: None,
        },
        refresh_in_progress: Arc::new(AtomicBool::new(false)),
        tracon: None,
    };
    let origin = format!("http://127.0.0.1:{port}");
    let local = Local {
        origin: origin.clone(),
    };
    let server = tokio::spawn(async move {
        axum::serve(listener, http::router(app, local))
            .await
            .unwrap();
    });
    let host = format!("127.0.0.1:{port}");
    let post = |path: String, body: String| {
        let (host, origin) = (host.clone(), origin.clone());
        async move { request(port, "POST", &host, Some(&origin), &path, &body).await }
    };

    let (status, board) = request(port, "GET", &host, None, "/api/board", "").await;
    assert_eq!(status, 200);
    assert_eq!(board["tracon"]["available"], false);

    let (_, task) = post("/api/tasks".into(), r#"{"title":"Local"}"#.into()).await;
    let id = task["id"].as_str().unwrap();
    assert!(task["tracon"].is_null());
    for (path, body) in [
        (
            format!("/api/tasks/{id}/tracon/start"),
            r#"{"repo_remote":"https://github.com/org/repo.git"}"#.to_string(),
        ),
        (
            format!("/api/tasks/{id}/tracon/link"),
            r#"{"work_id":"3f2a91"}"#.to_string(),
        ),
        ("/api/tracon/refresh".to_string(), "{}".to_string()),
    ] {
        let (status, error) = post(path.clone(), body).await;
        assert_eq!(status, 409, "{path}: {error}");
        assert_eq!(error["error"], "tracon_needs_plugin_mode", "{path}");
    }

    // A project's repository is Workboard's own, so it saves standalone.
    let (_, project) = post("/api/projects".into(), r#"{"name":"Feeds"}"#.into()).await;
    assert!(project["repo_remote"].is_null());
    let pid = project["id"].as_str().unwrap();
    let (status, saved) = request(
        port,
        "PUT",
        &host,
        Some(&origin),
        &format!("/api/projects/{pid}/repo"),
        r#"{"version":1,"repo_remote":"git@github.com:org/feeds.git"}"#,
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["repo_remote"], "git@github.com:org/feeds.git");
    assert_eq!(saved["version"], 2);
    let (status, error) = request(
        port,
        "PUT",
        &host,
        Some(&origin),
        &format!("/api/projects/{pid}/repo"),
        r#"{"version":2,"repo_remote":"not a remote"}"#,
    )
    .await;
    assert_eq!(
        (status, &error["error"]),
        (400, &serde_json::json!("invalid_request"))
    );
    server.abort();
}
