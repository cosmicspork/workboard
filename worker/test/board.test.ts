import { expect, test } from "vitest";
import { linkName, repoIdentity, shortName, startInTracon } from "../src/links";
import { op as call } from "./helpers";
import fixture from "./fixtures/board.json";

const op = (name: string, args?: object) => call("personal", name, args);
const add = async (title: string, more: object = {}) => (await op("task_create", { title, ...more })).body;

test("a task starts in Inbox and is replaced whole at the version it was read", async () => {
  const t = await add("  Write it up ", { tags: ["Person:Sam", "person:sam", "ops"], links: [{ url: "https://jira.example/browse/abc-12" }] });
  expect(t).toMatchObject({ state: "inbox", today: false, tags: ["person:sam", "ops"], version: 1, created_by: "operator" });
  expect(t.links).toEqual([{ url: "https://jira.example/browse/abc-12", label: null, name: "ABC-12" }]);
  // What `task` returns goes straight back, computed fields and all.
  const next = await op("task_update", { ...t, state: "next", today: true });
  expect(next.body).toMatchObject({ state: "next", today: true, version: 2, links: t.links });
  expect((await op("task_update", { ...t, title: "Late" })).status).toBe(409);
  expect((await op("task_update", { ...next.body, state: "later" })).body.message).toBe("Today is only valid for Next tasks");
  const { notes: _, ...partial } = next.body;
  expect((await op("task_update", partial)).body.message).toContain("missing field `notes`");
  expect((await op("task", { id: "nope" })).status).toBe(404);
});

test("bad input is refused", async () => {
  for (const [more, says] of [
    [{ links: [{ url: "javascript:alert(1)" }] }, "absolute HTTP"],
    [{ links: [{ url: "https://me:pw@x.example/" }] }, "without credentials"],
    [{ links: Array(31).fill({ url: "https://x.example" }) }, "at most 30 links"],
    [{ tags: ["two words"] }, "must be a name"],
    [{ project_id: "nope" }, "project does not exist"],
    [{ colour: "red" }, "unknown field"],
  ] as const) {
    const { status, body } = await op("task_create", { title: "x", ...more });
    expect(status, says).toBe(400);
    expect(body.message).toContain(says);
  }
  for (const title of ["", "  ", "null", "x".repeat(501)]) expect((await op("task_create", { title })).status).toBe(400);
  const t = await add("x");
  expect((await op("task_update", { ...t, review_on: "2026-02-30" })).status).toBe(400);
});

test("triage and assigning change every task or none", async () => {
  const tasks = [await add("a"), await add("b"), await add("c")];
  const items = tasks.map(({ id, version }) => ({ id, version }));
  const stale = [items[0], items[1], { ...items[2], version: 9 }];
  expect((await op("task_triage", { items: stale, state: "done", review_on: null })).status).toBe(409);
  expect((await op("board", { state: "inbox" })).body.tasks).toHaveLength(3);
  const moved = (await op("task_triage", { items, state: "later", review_on: "2027-01-04" })).body;
  expect(moved.map((t: any) => [t.title, t.state, t.review_on, t.version])).toEqual([["a", "later", "2027-01-04", 2], ["b", "later", "2027-01-04", 2], ["c", "later", "2027-01-04", 2]]);
  const project = (await op("project_create", { name: "P" })).body;
  const given = await op("task_assign_project", { items: moved, project_id: project.id });
  expect(given.status).toBe(400); // items carry only id and version
  const lean = moved.map(({ id, version }: any) => ({ id, version }));
  expect((await op("task_assign_project", { items: lean, project_id: project.id })).body.every((t: any) => t.project_id === project.id && t.version === 3)).toBe(true);
});

test("of writes raced from one version, one lands", async () => {
  const t = await add("x");
  const all = await Promise.all([1, 2, 3].map((n) => op("task_update", { ...t, title: `T${n}` })));
  expect(all.map((r) => r.status).sort()).toEqual([200, 409, 409]);
});

test("deleting a project can be undone, with its tasks", async () => {
  const p = (await op("project_create", { name: "Launch", repo_remote: "git@github.com:org/repo.git" })).body;
  const [kept, moved] = [await add("kept", { project_id: p.id }), await add("moved", { project_id: p.id })];
  expect((await op("project_delete", { id: p.id, version: 9 })).status).toBe(409);
  const gone = (await op("project_delete", { id: p.id, version: 1 })).body;
  expect((await op("projects")).body).toEqual([]);
  expect((await op("projects", { deleted: true })).body).toEqual([gone]);
  expect((await op("board", { project: "none" })).body.tasks).toHaveLength(2);

  // Editing a task meanwhile doesn't lose the project; giving it another does.
  const q = (await op("project_create", { name: "Other" })).body;
  const { body: seen } = await op("task", { id: kept.id });
  expect(seen.project_id).toBeNull();
  await op("task_update", { ...seen, title: "kept, edited" });
  await op("task_assign_project", { items: [{ id: moved.id, version: 1 }], project_id: q.id });
  expect((await op("project_restore", { id: p.id, version: gone.version })).body).toMatchObject({ name: "Launch", version: 3 });
  const after = (await op("board")).body.tasks;
  expect(after.map((t: any) => [t.title, t.project_id])).toEqual([["kept, edited", p.id], ["moved", q.id]]);
});

test("project names are unique among live ones, and an order names each once", async () => {
  const [a, b] = [(await op("project_create", { name: "A" })).body, (await op("project_create", { name: "B" })).body];
  expect((await op("project_create", { name: "a" })).body.message).toBe("a project named a already exists");
  expect((await op("project_order", { ids: [b.id, a.id] })).body.map((p: any) => p.name)).toEqual(["B", "A"]);
  for (const ids of [[a.id], [a.id, a.id], [a.id, "x"], []]) expect((await op("project_order", { ids })).status).toBe(400);
  await op("project_delete", { id: a.id, version: a.version });
  const again = await op("project_create", { name: "A" });
  expect(again.status).toBe(200);
  expect((await op("project_restore", { id: a.id, version: 2 })).body.message).toContain("already exists");
});

test("links get short names without being fetched", () => {
  for (const [url, name] of [
    ["https://acme.atlassian.net/browse/ABC-123?focusedCommentId=1", "ABC-123"],
    ["https://jira.example/jira/secure/RapidBoard.jspa?rapidView=4&selectedIssue=ABC-9", "ABC-9"],
    ["https://github.com/cosmicspork/hora/issues/45#issuecomment-1", "hora#45"],
    ["https://github.com/cosmicspork/hora/pull/46/files", "hora#46"],
    ["https://github.com/cosmicspork/hora/commit/1570137de95ce614", "hora@1570137"],
    ["http://127.0.0.1:7420/docs/personal/plan-hoja", "plan-hoja"],
    ["https://x.example/a/b", null],
    ["https://x.example/browse/", null],
  ] as const) expect(shortName(url), url).toBe(name);
  expect(linkName({ url: "https://x.example/a/b", label: null })).toBe("x.example/a/b");
  expect(linkName({ url: "https://github.com/o/r/pull/1", label: "The fix" })).toBe("The fix");
});

test("a pasted URL finds its task", async () => {
  await add("Ticket", { links: [{ url: "https://acme.atlassian.net/browse/ABC-1" }] });
  await add("Longer", { links: [{ url: "https://acme.atlassian.net/browse/ABC-12" }] });
  const find = async (query: string) => (await op("board", { query })).body.tasks.map((t: any) => t.title);
  expect(await find("https://acme.atlassian.net/browse/ABC-12/")).toEqual(["Longer"]);
  expect(await find("https://acme.atlassian.net/browse/ABC-12?atlOrigin=x#c")).toEqual(["Longer"]);
  expect(await find("https://other.example/browse/ABC-12")).toEqual([]);
  expect(await find("abc-12")).toEqual(["Longer"]);
  expect(await find("ticket")).toEqual(["Ticket"]);
});

test("Start in Tracon fills in Tracon's form", () => {
  for (const remote of ["git@github.com:org/repo.git", "https://github.com/org/repo", "ssh://git@github.com:22/org/repo.git"]) expect(repoIdentity(remote)).toBe("github.com/org/repo");
  const task = { title: "Fix & ship", next_action: "Look", notes: "", tags: [], links: [{ url: "https://github.com/o/r/issues/1", label: null }] };
  const url = new URL(startInTracon("https://tracon.example/", task, "git@github.com:org/repo.git", "https://workboard.example/#/personal/task/1"));
  expect(url.search).toBe("");
  const params = new URLSearchParams(url.hash.slice(1));
  expect(params.get("prompt")).toBe("Fix & ship\n\nNext action: Look\n\nLinks:\n- r#1: https://github.com/o/r/issues/1");
  expect([params.get("repository"), params.get("origin")]).toEqual(["github.com/org/repo", "https://workboard.example/#/personal/task/1"]);
});

test("the Rust board imports into an empty space, whole", async () => {
  const load = async (space: string, data: unknown) => {
    const { send } = await import("./helpers");
    const res = await send(`/api/${space}/import`, { method: "POST", body: JSON.stringify(data) });
    return { status: res.status, body: (await res.json()) as any };
  };
  const broken = structuredClone(fixture) as any;
  broken.tasks.at(-1).project_id = "nope";
  expect((await load("work", broken)).status).toBe(500);
  expect((await call("work", "board")).body.tasks).toEqual([]);

  expect((await load("work", fixture)).body).toEqual({ projects: fixture.projects.length, tasks: fixture.tasks.length });
  const { tasks, projects } = (await call("work", "board")).body;
  const strip = ({ created_by: _c, updated_by: _u, links, ...t }: any) => ({ ...t, links: links.map(({ name: _n, ...l }: any) => l) });
  const byId = (a: any, b: any) => (a.id < b.id ? -1 : 1);
  expect(tasks.map(strip).sort(byId)).toEqual([...fixture.tasks].sort(byId));
  expect(projects.map(({ updated_by: _, ...p }: any) => p)).toEqual(fixture.projects);
  expect((await load("work", fixture)).body.message).toContain("already holds");
  expect((await op("board")).body.tasks).toEqual([]);
  expect((await load("personal", fixture)).status).toBe(200); // a space of its own
  expect((await load("personal", { format: "other" })).status).toBe(400);
});
