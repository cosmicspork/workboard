//! `workboard export --data <dir> --json`: the board as the Worker takes it.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use url::Url;
use workboard::model::{
    CreateProject, CreateTask, Identity, Link, ParentIssue, Snapshot, SourceIssue, UpdateTask,
};
use workboard::store::Store;

const NOW: &str = "2026-12-01T09:00:00.000Z";

fn issue(id: &str, key: &str, summary: &str, parent: Option<&str>) -> SourceIssue {
    SourceIssue {
        id: id.into(),
        key: key.into(),
        summary: summary.into(),
        status_name: "To Do".into(),
        status_category: "new".into(),
        priority: None,
        issue_type: Some("Story".into()),
        labels: vec!["phase-3".into()],
        parent: parent.map(|key| ParentIssue {
            key: key.into(),
            summary: None,
            issue_type: Some("Epic".into()),
        }),
    }
}

/// A board with everything the export has to translate.
fn board(dir: &Path) {
    let site = Url::parse("https://example.atlassian.net").unwrap();
    let store = Store::open(dir, Some(&site)).unwrap();
    let project = |name: &str, keys: &[&str]| {
        let input = CreateProject {
            name: name.into(),
            target_on: Some("2027-03-01".into()),
            jira_keys: keys.iter().map(|k| k.to_string()).collect(),
        };
        store.create_project(input).unwrap()
    };
    let epic = project("Epic work", &["ABC-1"]);
    let other = project("Other", &[]);
    let repo = "git@github.com:org/repo.git";
    store.set_project_repo(&other.id, 1, Some(repo)).unwrap();
    let identity = Identity {
        site: "example.atlassian.net".into(),
        account_email: "user@example.com".into(),
    };
    let issues = [
        issue("10", "ABC-2", "From the epic", Some("ABC-1")),
        issue("11", "XYZ-7", "Renamed here", None),
    ];
    store.apply_refresh(&identity, &issues, NOW).unwrap();

    let ticket = "https://example.atlassian.net/browse/XYZ-7";
    let tasks = store.board("2026-12-01".into(), false).unwrap().tasks;
    let renamed = tasks.iter().find(|t| t.title == "Renamed here").unwrap();
    let edit = UpdateTask {
        version: 1,
        title_override: Some("My own title".into()),
        next_action: "Ask Sam".into(),
        notes: "Some *notes* ✓".into(),
        state: "waiting".into(),
        today: false,
        waiting_for: Some("Sam".into()),
        review_on: Some("2026-12-24".into()),
        links: vec![
            Link {
                label: "The ticket".into(),
                url: ticket.into(),
            },
            Link {
                label: "Design".into(),
                url: "https://docs.example.com/design".into(),
            },
        ],
        project_id: Some(other.id.clone()),
        tags: vec!["person:sam".into()],
    };
    store.update(&renamed.id, edit).unwrap();
    let plain = CreateTask {
        title: "Not in Jira".into(),
        next_action: String::new(),
        notes: String::new(),
        links: vec![],
        project_id: Some(epic.id),
        tags: vec![],
    };
    let plain = store.create(plain).unwrap();
    let snapshot = Snapshot {
        change_url: Some("https://github.com/org/repo/pull/5".into()),
        ..Snapshot::default()
    };
    store
        .link_tracon(&plain.id, "01a2be02", true, &snapshot, NOW)
        .unwrap();
}

fn export(dir: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_workboard"))
        .args(["export", "--json", "--data"])
        .arg(dir)
        .output()
        .unwrap()
}

fn fields(rows: &Value) -> BTreeSet<&String> {
    let rows = rows.as_array().unwrap();
    rows.iter()
        .flat_map(|r| r.as_object().unwrap().keys())
        .collect()
}

#[test]
fn a_jira_task_becomes_a_plain_one_that_links_to_its_ticket() {
    let dir = tempfile::tempdir().unwrap();
    board(dir.path());

    // Without the site there is nothing to link to, so nothing is dropped quietly.
    let refused = export(dir.path());
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("add jira_site to"));

    let config = "jira_site = \"https://example.atlassian.net\"\n";
    std::fs::write(dir.path().join("plugin.toml"), config).unwrap();
    let out = export(dir.path());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    if let Some(path) = std::env::var_os("WORKBOARD_WRITE_FIXTURE") {
        std::fs::write(path, &out.stdout).unwrap();
    }
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["format"], "workboard-board-1");
    let project = |name: &str| {
        let projects = data["projects"].as_array().unwrap();
        projects.iter().find(|p| p["name"] == name).unwrap()
    };
    let task = |title: &str| {
        let tasks = data["tasks"].as_array().unwrap();
        tasks.iter().find(|t| t["title"] == title).unwrap()
    };
    assert_eq!(data["tasks"].as_array().unwrap().len(), 3);

    // The summary is its title, and the project its epic matched is its own.
    let epic = task("From the epic");
    assert_eq!(epic["project_id"], project("Epic work")["id"]);
    assert_eq!(epic["state"], "inbox");
    assert_eq!(
        epic["links"],
        json!([{"url": "https://example.atlassian.net/browse/ABC-2", "label": "ABC-2"}])
    );
    // What the person wrote stays, and the ticket is linked once.
    let renamed = task("My own title");
    assert_eq!(renamed["project_id"], project("Other")["id"]);
    assert_eq!(renamed["waiting_for"], "Sam");
    assert_eq!(renamed["review_on"], "2026-12-24");
    assert_eq!(renamed["tags"], json!(["person:sam"]));
    assert_eq!(renamed["version"], 2);
    assert_eq!(
        renamed["links"],
        json!([
            {"url": "https://example.atlassian.net/browse/XYZ-7", "label": "XYZ-7"},
            {"url": "https://docs.example.com/design", "label": "Design"},
        ])
    );
    assert_eq!(
        task("Not in Jira")["links"],
        json!([{"url": "https://github.com/org/repo/pull/5", "label": null}])
    );

    // The Worker's import test reads a file this wrote; the two agree on its shape.
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/worker/test/fixtures/board.json"
    );
    let fixture: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    assert_eq!(fields(&fixture["tasks"]), fields(&data["tasks"]));
    assert_eq!(fields(&fixture["projects"]), fields(&data["projects"]));
}

#[test]
fn an_export_needs_a_board_and_somewhere_to_go() {
    let dir = tempfile::tempdir().unwrap();
    let out = export(dir.path());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no workboard.sqlite3"));
    let out = Command::new(env!("CARGO_BIN_EXE_workboard"))
        .args(["export", "--data"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
}
