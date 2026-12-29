import { env } from "cloudflare:workers";
import { expect, test } from "vitest";
import worker from "../src/index";
import { HOME, HOST, MAC, ME, op, rpc, send, token, tool } from "./helpers";

const BOTH = { common_name: "both.access" };

test("nothing answers without a token Access signed for this application", async () => {
  for (const path of ["/", "/api/spaces", "/mcp", "/mcp/work", "/assets/x.js"]) expect((await send(path, {}, null)).status, path).toBe(401);
  const get = (jwt: string, e = env) => worker.fetch(new Request(`${HOST}/api/spaces`, { headers: { "Cf-Access-Jwt-Assertion": jwt } }), e);
  expect((await get(await token(ME))).status).toBe(200);
  expect((await get(await token(ME, { foreignKey: true }))).status).toBe(401);
  expect((await get(await token({ ...ME, aud: ["another-app"] }))).status).toBe(401);
  expect((await get(await token({ ...ME, exp: 1 }))).status).toBe(401);
  expect((await get(await token({ ...ME, aud: [""] }), { ...env, ACCESS_AUD: "" })).status).toBe(401);
  const elsewhere = new Request("https://workboard.x.workers.dev/api/spaces", { headers: { "Cf-Access-Jwt-Assertion": await token(ME) } });
  expect((await worker.fetch(elsewhere, env)).status).toBe(404);
});

test("another site can't write with the operator's cookie", async () => {
  const post = (headers: Record<string, string>) => send("/api/personal/ops/task_create", { method: "POST", body: '{"title":"x"}', headers });
  expect((await post({ Origin: "https://go.joshbowen.net" })).status).toBe(403);
  expect((await post({ "Sec-Fetch-Site": "same-site" })).status).toBe(403);
  expect((await post({ "Content-Type": "text/plain" })).status).toBe(400);
  expect((await post({ Origin: HOST })).status).toBe(200);
});

test("a token reaches the spaces that list it and no other", async () => {
  await op("work", "task_create", { title: "Work secret" });
  const mine = await tool("task_create", { title: "Mine" });
  expect(mine.body).toMatchObject({ title: "Mine", created_by: "agent:tracon" });
  expect((await tool("board")).body).toMatchObject({ space: "personal", tasks: [{ title: "Mine" }] });
  expect((await tool("board", {}, HOME, "/mcp/personal")).body.space).toBe("personal");
  expect((await tool("board", {}, MAC)).body).toMatchObject({ space: "work", tasks: [{ title: "Work secret" }] });

  // Another space and one that doesn't exist answer the same.
  const [other, none] = await Promise.all(["/mcp/work", "/mcp/nowhere"].map((p) => rpc({ method: "tools/list" }, HOME, p)));
  expect([other!.status, none!.status]).toEqual([403, 403]);
  expect(await other!.text()).toBe(await none!.text());
  expect((await rpc({ method: "tools/list" }, HOME, "/mcp/__proto__")).status).toBe(403);
  for (const p of ["/mcp", "/mcp/personal", "/mcp/work"]) {
    expect((await rpc({ method: "tools/list" }, { common_name: "stranger.access" }, p)).status, p).toBe(403);
  }
  for (const p of ["/", "/api/spaces", "/api/personal/ops/board"]) expect((await send(p, {}, HOME)).status, p).toBe(403);
});

test("a token with two spaces, or a person, names the space in the URL", async () => {
  for (const claims of [BOTH, ME]) {
    expect((await rpc({ method: "tools/list" }, claims)).status).toBe(400);
    expect((await tool("board", {}, claims, "/mcp/work")).body.space).toBe("work");
  }
  expect((await tool("task_create", { title: "x" }, ME, "/mcp/work")).body.created_by).toBe("agent:operator@example.com");
});

test("ids from one space do nothing in another", async () => {
  const project = (await op("work", "project_create", { name: "Launch" })).body;
  const task = (await op("work", "task_create", { title: "Secret", project_id: project.id })).body;
  const items = [{ id: task.id, version: 1 }];
  const calls: [string, object][] = [
    ["task", { id: task.id }],
    ["task_update", { ...task, title: "Changed" , project_id: null}],
    ["task_triage", { items, state: "done", review_on: null }],
    ["task_assign_project", { items, project_id: null }],
    ["task_create", { title: "Borrowed", project_id: project.id }],
    ["project_update", { id: project.id, version: 1, name: "Changed", target_on: null, repo_remote: null }],
    ["project_delete", { id: project.id, version: 1 }],
    ["project_restore", { id: project.id, version: 1 }],
    ["project_order", { ids: [project.id] }],
  ];
  for (const [name, args] of calls) {
    const { error, body } = await tool(name, args);
    expect(error, name).toBe(true);
    expect(JSON.stringify(body), name).not.toMatch(/Secret|Launch/);
  }
  expect((await tool("board", { query: "Secret" })).body).toMatchObject({ tasks: [], projects: [] });
  expect((await op("work", "task", { id: task.id })).body).toEqual(task);
  expect((await op("work", "projects")).body).toEqual([project]);
  // The schema holds it too, whatever the code above does.
  const cross = env.DB.prepare("UPDATE task SET project_id='nope' WHERE id=?1").bind(task.id).run();
  await expect(cross).rejects.toThrow(/FOREIGN KEY/);
});

test("the page is told the spaces, not their tokens", async () => {
  const res = await send("/api/spaces");
  expect(await res.json()).toEqual([
    { id: "personal", label: "Personal", tracon: "https://tracon.example" },
    { id: "work", label: "Work", tracon: null },
  ]);
  expect((await op("nowhere", "board")).status).toBe(404);
});
