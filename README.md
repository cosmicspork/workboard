# Workboard

A local morning board for personal commitments, with an explicitly refreshed, read-only Jira snapshot. Jira owns ticket facts; Workboard owns your states, Today selections, priorities, tags, notes, next actions, review dates, and links. It does not update Jira or hand work to Tracon automatically.

## Install and launch

Requires Rust/Cargo and Bun for building. Jira refresh runs [jira-review](https://github.com/cosmicspork/jira-review), which holds the Jira credential; Workboard never sees it:

```sh
bun install --cwd spa
bun run --cwd spa build
cargo install --path . --locked
jira-review login                # once: store the Jira credential in the keyring
workboard serve --port 4510 --jira-site https://your-site.atlassian.net
```

Each refresh starts `jira-review [--profile P] mcp` as a child, pages its `search` tool over stdin and stdout, and stops it; nothing else talks to Jira and no Tracon node is needed. jira-review finds its own credential: its environment (Workboard's, which the child inherits), a `.env` in the directory Workboard was started from, or the keyring entry for the profile (`default` unless `--jira-profile`, or jira-review's own `JIRA_REVIEW_PROFILE`, says otherwise). A refresh gives up after two minutes, and a missing program is reported as such.

Open `http://localhost:4510/` (or `http://127.0.0.1:4510/`). The server runs only while this command is running; it does not install a login item or background service. Build the frontend before compiling Rust: assets are embedded in the executable and a missing `spa/dist` fails compilation.

The database is `$HOME/.local/share/workboard/workboard.sqlite3` by default. `--data-dir PATH` overrides `WORKBOARD_DATA_DIR`; both replace the default directory. The directory and database are private (0700/0600). Back up the database and its WAL sidecars together when the server is stopped. Migrations are versioned; a database from a newer application version is rejected instead of recreated.

Options: `--port` changes the loopback port (default 4510), `--jira-site` (or `WORKBOARD_JIRA_SITE`) sets your HTTPS Jira origin, such as `https://example.atlassian.net` (it has no default), `--jira-review` (or `WORKBOARD_JIRA_REVIEW`) names the jira-review program (default `jira-review` on `PATH`), and `--jira-profile` (or `WORKBOARD_JIRA_PROFILE`) names the jira-review profile to read Jira with. Bind remains `127.0.0.1`; both `localhost` and `127.0.0.1` work in the browser. Each mutation must send an Origin matching its own Host, and other hosts are rejected. Use a different port if 4510 is occupied.

The favicon is `spa/public/workboard.svg`: three board columns of cards on Tracon's dark ground, one card in the accent blue. `bun run --cwd spa icons` regenerates 16px/32px PNGs, a two-size `.ico`, and a 180px Apple touch icon from it. The SPA build runs this generator automatically; rebuild and reinstall the Rust executable after changing the SVG because assets are embedded. Tracon's navigation shows a separate glyph, `spa/public/plugin-icon.svg` (see below).

## As a Tracon plugin

Workboard also ships as a [Tracon](https://github.com/cosmicspork/tracon) plugin with a UI. Install it on a node with:

```sh
tracon plugin add cosmicspork/workboard
```

The board then appears in Tracon's **Plugins** section, one instance per channel. Its navigation icon is `[ui] icon` in `tracon-plugin.toml`, `ui/plugin-icon.svg`: the same cards as a mid-grey line glyph, fixed rather than themed because the node shows it with `<img>`. The node starts `workboard serve --socket <path> --data <dir> --node-socket <path>` (with `--read-only` on a node that holds only a read copy; see [Replicated data](#replicated-data)), serves the SPA from the release archive's `ui/` itself, and forwards the SPA's API requests to Workboard as the operator, each carrying a context the node signs. Workboard answers only those requests on `/api` (any other is refused with 401), and offers the board's operations as tools (see [Agent tools](#agent-tools)).

Configure an instance in `<data>/plugin.toml`; the node gives plugins no other way:

```toml
jira_site = "https://your-site.atlassian.net"   # needed for Refresh Jira and browse links
jira_profile = "work"                           # optional; which Jira binding a refresh is lent
```

Without `jira_site` the board works, Jira keys show without links, and **Refresh Jira** says which file to edit. Restart the plugin after changing the file. (`tracon_url`, which 0.3 read, is no longer used and is ignored.)

A refresh calls the [jira-review](https://github.com/cosmicspork/jira-review) plugin's `search` through the node, as Workboard: the manifest names the node method `tools/call`, and the node hands Workboard a socket for it (`--node-socket`). So jira-review must be installed on the node (`tracon plugin add cosmicspork/jira-review`), and the call runs on the instance's own channel with that channel's Jira credential:

- Without `jira_profile`, the call carries no `profile` and is lent the channel's `jira` binding. With `jira_profile = "P"` it passes `profile: "P"` and is lent `jira-P` instead, which the channel must bind.
- The node decides the call by its signed policy and jira-review's `[[plugin]]` entry, like any call, but a call from a plugin is never held for a card: one that would be asked is refused. The shipped working agreements (bundle v26 and later) allow `jira-review__search` by name, so it runs with no configuration. On a node whose bundle does not, add `allow = ["search"]` to the `[[plugin]]` entry for `jira-review` in `node.toml`.
- A refusal or failure leaves the board as it was, shows the reason's kind on the page, and logs the node's full answer to the plugin log (`tracon plugin logs workboard`). The node logs the call on the channel under `plugin:workboard`.

### Tracon work items

Under Tracon, a task can be taken through the whole change from the board: prioritize it here, start it in Tracon, and see where it stands. Tracon stays unaware of Workboard; Workboard owns the link, and Jira stays read-only. The manifest names the node methods `work/create`, `work/show`, `work/list` and `events/subscribe` for this (a node new enough to serve them, from cosmicspork/tracon#1238 and #1239; working agreements bundle v31 and later allow all four for plugins).

| Fact | Owner |
|---|---|
| Ticket scope and status | Jira (read-only snapshot) |
| Order, next action, Today, review date, task state | Workboard |
| Plan, execution, publication, merge | The Tracon work item |
| Title and body | Copied once when the item is created, then Tracon's |

- **Start in Tracon** (in the task editor) creates one item in a repository's project: the task's project's **Repository** (set under Projects), or a remote URL entered there, optionally saved to the project. The item is titled `<KEY>: <summary>` for a Jira task (the task's title otherwise), and its body has the Jira link, the description read with jira-review's `issue` through the node, and the task's next action and notes. Its `origin_ref` is the task's id. Starting a task that has an item is refused.
- **Link** an existing item by its id instead (checked with `work/show`), and **Unlink** to forget it: unlinking clears only Workboard's link and leaves the item alone.
- Each linked task shows a stage badge: Ready, Blocked, Planning, Executing, Published (linking the change), Merged, Closed, or Deleted in Tracon. The filters **In Tracon** and **Merged, not done** find them. Task state is never changed automatically: close the task here when you are done.
- The items Workboard created follow live: in plugin mode, on the node that owns the data, a background task loops on `events/subscribe { topics: ["work"] }`, so a claim, publish or merge moves the badge on an open page within seconds (the page polls a cheap change counter, `GET /api/tracon/changes`, and reloads the board when it moves). The cursor is kept in the database after each batch, so a restart of the plugin or the node carries on without a gap; an expired cursor resyncs with `work/list { origin: "self" }` and carries on. Transport errors back off from 1 s to 60 s.
- Items linked by id that Workboard didn't create don't arrive as events: they refresh with `work/show` when the page loads and with **Refresh Jira**. On a node that refuses `events/subscribe` (older, or a policy that denies it), every linked item refreshes that way instead, with `work/list` for the ones Workboard created, and the sidebar says live updates are unavailable.

Without `--node-socket` (standalone, or an older node), the Tracon controls are hidden and the Tracon routes answer `tracon_needs_plugin_mode`.

### Replicated data

From Tracon 0.69 the manifest sets `replica = "snapshot"`: on a channel held by more than one node, one node owns Workboard's data (named in Tracon's Settings > Channels > Plugins), and the channel's other nodes keep a read copy and send writes to the owner. Older nodes refuse the manifest.

- **Export.** A few seconds after a write tool's call settles, and every ten minutes, the owner runs `workboard export --data <data> --out <empty dir>` with an empty environment (but for `TRACON_CONTRACT`) in the data directory. It writes `workboard.sqlite3` with `VACUUM INTO`, so `serve` keeps running, in rollback-journal mode with no `-wal`/`-shm` sidecars, and prints `{"schema": N}` as its last line: the database's schema version, `data_schema` in the manifest. Following Tracon's events (the cursor, and how following goes) is left out: that is the owner's connection to its own node, and a node the data moves to starts following afresh. A data directory with no database exports an empty board. The node sends the copy to the other nodes, at most 64 MiB, and an export identical to the last is not sent again.
- **`plugin.toml` goes too**, rewritten with only `jira_site` and `jira_profile`. A read copy needs the site for browse links, and the same snapshot is what Tracon hands over when the data moves to another node, which then refreshes with the same settings. Neither is a secret: the Jira credential stays in the node.
- **Read copies.** Other nodes start `serve --read-only --data <copy>`. It opens the copy without writing anything to its directory (SQLite `mode=ro`, `immutable`, `query_only`); a copy of an older schema is migrated in memory, and one of a newer schema is refused. Reads, as tools and on the page, answer as on the owner. Every write is refused with `read_only` (HTTP 409) and a message saying the data is owned by another node: each write tool, each write route of the page, **Refresh Jira** and the Tracon refresh. Nothing runs in the background: no `events/subscribe` loop, and the page does not refresh linked items on load. The page shows a banner saying it is a read copy, so edit on the owner's page.
- **Writes from agents** on a node that does not own the data are sent to the owner by Tracon, as each `[[tool]]`'s `replica` says. The board's own edits are `"queue"`: held for the owner while it is away, and each still a card there, refused as stale if the board moved meanwhile. `task_tracon_start` and `task_tracon_link` are `"owner"`, refused while the owner is away: they create or check a work item through the owner's node (and read Jira with its credential), and the caller needs that answer now. The reads are `"read"`.
- **Who and when.** A write another node sent carries `caller.node` and `caller.called_ms`. Workboard logs the node with the caller, and records `called_ms` as the time on the tasks and projects the write creates or changes (`created_at`, `updated_at`), so a write that waited for the owner says when it was made. A time later than the owner's clock is taken as now.
- A Jira refresh runs only on the owner: it calls jira-review's `search` through the owner's node with that node's Jira credential.

To move an existing standalone board into an instance, stop both, then copy `~/.local/share/workboard/workboard.sqlite3` and any `-wal`/`-shm` sidecars into the instance's `<data>` directory under the same names. Keep the files private (0600).

Links that open in a new tab (Jira keys, task links) do not open from inside Tracon's frame for now; copy them instead, or use the standalone board.

## Agent tools

An agent reads and changes the board through the same operations as the page, as itself: every HTTP route is one tool, and every tool is one route. Both come from one table (`src/ops.rs`) and run the same store functions, and `tests/parity.rs` fails when the manifest, either tool list, the routes the server answers, or a call the SPA makes drifts from it.

| Tool | Route | Does |
|---|---|---|
| `board` | `GET /api/board` | The board: projects, tasks (with any linked Tracon item and its stage) and the last refreshes. Optional filters `project` (an id, or `none`), `tag`, `state` and `tracon` (`linked` or `merged_open`), as query parameters or arguments. |
| `task` | `GET /api/tasks/{id}` | One task. |
| `projects` | `GET /api/projects` | The projects in priority order. |
| `task_create` | `POST /api/tasks` | Add a task to Inbox. |
| `task_update` | `PUT /api/tasks/{id}` | Replace a task's own fields. Every field is sent, with the task's `version`. |
| `task_triage` | `POST /api/tasks/triage` | Move tasks to Next, Later or Done and set their review date. |
| `task_assign_project` | `POST /api/tasks/project` | Choose or clear a project for tasks. |
| `project_create` | `POST /api/projects` | Add a project. |
| `project_update` | `PUT /api/projects/{id}` | Rename a project or change its target or Jira keys. |
| `project_delete` | `DELETE /api/projects/{id}` | Delete a project. |
| `project_order` | `POST /api/projects/order` | Set the projects' priority order. |
| `project_set_repo` | `PUT /api/projects/{id}/repo` | Set or clear a project's repository for "Start in Tracon". |
| `task_tracon_start` | `POST /api/tasks/{id}/tracon/start` | Create a Tracon work item for a task and link it. Under Tracon only. |
| `task_tracon_link` | `POST /api/tasks/{id}/tracon/link` | Link a task to an existing Tracon work item. Under Tracon only. |
| `task_tracon_unlink` | `POST /api/tasks/{id}/tracon/unlink` | Forget a task's Tracon work item; the item is left alone. |

A tool's arguments are the route's path parameters plus its JSON body (or its query string, for a `GET`): `PUT /api/tasks/{id}` with `{"version": 3, ...}` is `task_update` with `{"id": "...", "version": 3, ...}`. Two things are on one side only, on purpose (`ops::HTTP_ONLY`, `ops::TOOL_ONLY`):

- `POST /api/jira/refresh` is not a tool. A refresh reads Jira as Workboard itself: under Tracon it calls jira-review's `search` as this plugin, a call the node never holds for a card, and standalone it runs jira-review with your own credential. A refresh as a tool would let an agent borrow that access. An agent that wants fresh Jira facts calls jira-review's `search` under its own policy.
- `POST /api/tracon/refresh` is not a tool either, for the same reason: it reads the linked items as Workboard. An agent reads them with Tracon's own work tools. Nor is `GET /api/tracon/changes`, the page's change counter, which carries no board data.
- `proposal_status` is a tool of the standalone `mcp` mode only, for hearing what the person decided in `workboard review`.

Under Tracon (`serve --socket`), the tools are `workboard__board` and so on:

- **Reads** answer the agent directly. Tracon asks the operator about any plugin tool its policy does not name, so add `allow = ["board", "task", "projects"]` to the `[[plugin]]` entry for `workboard` to let them run unattended.
- **Writes** are consequential: every call is a card for the operator, never allowed by name. The card shows Workboard's preview of the change, the current values next to the proposed ones (`tracon/preview`), and `next_action` and `notes` are marked as Markdown so the card renders them. A write runs only from an approved card (Workboard refuses one with no `approval_id`), and only against what that card showed: if the task's `version` has moved, or the preview no longer matches the board, it is refused as stale (`data.stale`) and nothing is written. The agent reads again and asks anew.
- **Who** is the caller the node attests in the signed context, never a name in the arguments. Workboard keeps no history of edits, so it logs each write with that caller, session, harness, approval and (for a write another node sent) that node in the plugin log (`tracon plugin logs workboard`); the node's own log records the call too. The page's API answers only the operator (`tracon/ui`), so an agent cannot borrow the operator's identity through it.

Without Tracon, `workboard mcp` is an MCP server on stdin and stdout with the same tools, for any agent client. Reads answer from the board; a write returns a `proposal_id` and its preview, and waits in `<data-dir>/proposals/` for you:

```sh
workboard review                 # what is waiting
workboard review show <id>       # the change, and whether the board has moved since
workboard review approve <id>    # apply it, unless the board has moved (then: stale)
workboard review reject <id> --reason "not now"
```

The agent hears the decision with `proposal_status`. `workboard op` lists the operations and `workboard op <name> '<json>'` runs one as you, as the page would. `mcp`, `review` and `op` take `--data-dir` (or `WORKBOARD_DATA_DIR`) and an optional `--jira-site` for browse links, and need no Tracon.

## Daily use

- Add standalone work with **Add task**, including a next action and optional HTTP(S) links. New work enters Inbox.
- Refresh Jira with **Refresh Jira** only when wanted. All assigned issues are cached; only source issues whose status **category** is not `done` create Inbox tasks. Browse links are generated from the configured Jira site, not from issue `self` URLs.
- Triage Inbox with the editor or checkbox selection and **Move to Next**, **Move to Later**, or **Dismiss to Done**. Manual task states do not update Jira. Source completion never silently completes your task; disappearing from assigned results is labeled as unknown, not deleted.
- Order your priorities under **Projects**. Next, Waiting, and Later group tasks under them in that order, with unassigned work last. A project's Jira keys can be issue or epic keys (`APP-264`, matching the issue and its children) or project keys (`APP`, catching any other issue in that Jira project); a key belongs to at most one project. Choosing a project on a task overrides the Jira match. Inbox can assign a project to its selection.
- Tag tasks with `name` or `key:value` tags such as `person:sam`, `repo:gateway`, or `kind:ops`. Imported issues also carry read-only Jira tags (`jira:app`, `epic:app-264`, `label:phase-3`) derived at read time, so a refresh never changes your own tags. Filter by project and by tags (all selected tags must match); search covers titles, next actions, notes, Jira keys, and tags. The last filter is remembered in this browser.
- Mark a Next task **Today** to focus on it in Morning. Today persists overnight. Waiting/Later tasks with review dates on or before the server's local date appear in **Review due**; snoozing changes only the review date. Done tasks can be reopened explicitly.
- Edit the personal title to override an imported Jira summary; clear it to follow the source title again. Links are displayed as text and open in a separate tab without background fetching. Add Jira, MR, Tracon, or communications links manually as needed.

Refresh pages through jira-review's `search` (`page: true`, following `next_cursor`): through the node under Tracon, or a `jira-review mcp` child standalone (see above). The Jira site and account jira-review reports are bound at the first successful refresh. A changed identity, a missing jira-review, a refusal by Tracon's policy, a missing credential, a timeout, or a malformed response leaves prior snapshots and decisions intact and displays a recovery message. Configure the Jira credential in jira-review or Tracon, not here. No background Jira polling occurs.

## On Cloudflare

`worker/` is Workboard as a Cloudflare Worker over D1, on one host behind Cloudflare Access, with its page in `web/`. It will replace the plugin; until your board has moved, the plugin is the real one.

It knows nothing of Jira. A task is Workboard's own and carries any number of links, to a ticket, a pull request, a document. Links are never fetched: a Jira, GitHub or Tracon URL gets a short name read from its shape (`ABC-123`, `hora#45`), and pasting such a URL into the search finds its task.

**Spaces** are separate boards, set in `SPACES` in `worker/wrangler.jsonc`. Each has its own projects, tasks and tags, and nothing refers to or moves to another.

- **You** see every space and switch between them; the page always names the one you are in, and no view combines them.
- **An agent** gets the spaces that list its Access service token under `agents`, at `/mcp/<space>`, or at `/mcp` when it has only one. A token listed nowhere is refused, and no tool takes a space as input.

All spaces are in one database in one Cloudflare account. To keep a board in another account, deploy the Worker there too.

The tools keep the plugin's names, without the Jira and Tracon ones; `project_update` also sets the repository, in place of `project_set_repo`. `board` also takes a `query`, and `project_restore` undoes `project_delete`. An agent's writes apply at once, so put them under `ask` where it reaches them. "Start in Tracon" on a task is a link that fills in a new session's form (it needs Tracon's `app-links` Labs setting) and starts nothing.

To set it up:

1. `bunx wrangler d1 create workboard` in `worker/`, and put the ID in `worker/wrangler.jsonc`.
2. Create an Access application for the host in `wrangler.jsonc`, with an Allow policy that names only you and a Service Auth policy for each agent's service token. Put its audience tag in `ACCESS_AUD` (every request is refused while that is empty), and each token's client ID under the spaces it may use.
3. Add the repository secrets `CLOUDFLARE_API_TOKEN` (Workers and D1 edit) and `CLOUDFLARE_ACCOUNT_ID`, and run the `deploy` workflow.

In Tracon, a space is an `[[mcp_server]]` whose `headers` send the service token as `CF-Access-Client-Id` and `CF-Access-Client-Secret`.

### Moving a board there

1. Where the board is, run `workboard export --data <data dir> --json > board.json`. It is safe while Workboard runs, and changes nothing.
2. On the new page, choose the space, open Projects and pick that file. It goes only into an empty space, whole or not at all.
3. Compare the boards before you stop using the old one. What is added there after the export is not carried over.

A task from Jira becomes a plain task with the title it showed, linked to its ticket, in the project it was shown under. Its status, priority, Jira labels and assignee are not kept, nor are projects' Jira keys. A linked Tracon item's pull request is kept as a link.

## License

[MIT](LICENSE)

## Development

```sh
bun run --cwd spa build
cargo build --locked
cargo test --locked
bun run --cwd spa check
bun run --cwd spa test
```

The Jira tests drive a Python stand-in for `jira-review mcp` (`tests/support/fake_jira_review.py`), so `cargo test` needs `python3` on `PATH`, and a fake node socket for plugin mode.

The API is single-user and local-only: JSON under `/api`, one route per operation in `src/ops.rs` (add an operation there, not a route in `src/http.rs`), optimistic task versions for edits, `GET /api/tasks/{id}` to read one task by the Workboard ID shown in its editor, 64 KiB request cap, same-origin mutation protection (in plugin mode, the node's signed caller context instead), and no login or CORS surface. The SPA uses only relative URLs, since Tracon serves it under a path prefix. Frontend list selection, grouping, and filtering live in `spa/src/lib/views.ts`; transactional persistence, project resolution, and snapshot reconciliation live in `src/store.rs`.

Releases are cut with [release-please](https://github.com/googleapis/release-please). Each merge to `main` updates a release PR that bumps the version in `Cargo.toml`, `Cargo.lock`, `tracon-plugin.toml` and `spa/package.json` together and writes `CHANGELOG.md` from the conventional-commit PR titles (`feat` bumps the minor version, `fix` the patch, and before 1.0 a breaking change bumps the minor). Merging the release PR tags `v<version>`, creates the GitHub release, and the release workflow attaches `workboard-<version>-<target>.tar.gz` for each target (holding `tracon-plugin.toml`, `bin/workboard` and `ui/`) with `checksums.txt` and build provenance attestations.

`worker/` and `web/` have their own checks: `bun install`, then `bun run typecheck` and `bun run test` in `worker/`, and `bun run check`, `bun run test` and `bun run build` in `web/`. `bun run dev` in `worker/` serves the built page on localhost with a stand-in for Access. `worker/test/fixtures/board.json` is what the export prints for the board `tests/export_board.rs` makes; `WORKBOARD_WRITE_FIXTURE=<path>` rewrites it.
