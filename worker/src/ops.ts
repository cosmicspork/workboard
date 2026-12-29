// Every action Workboard offers, named and described once. The page's API and
// the MCP tools are both this list, run in the space the caller was let into.
import { WorkboardError } from "./errors";
import { check, type Schema } from "./schema";
import type { Store } from "./store";

interface Op {
  description: string;
  write: boolean;
  input: Schema;
  /* Arguments reach this checked against `input`. */
  run: (store: Store, args: any) => Promise<unknown>;
}

const str = (description: string): Schema => ({ type: "string", description });
const maybe = (description: string): Schema => ({ type: ["string", "null"], description });
const object = (properties: Record<string, Schema>, required: string[] = [], strict = true): Schema => ({
  type: "object",
  properties,
  required,
  ...(strict ? { additionalProperties: false } : {}),
});
/** An input that replaces every field: all are required, and what else a read returned is ignored. */
const whole = (properties: Record<string, Schema>): Schema => object(properties, Object.keys(properties), false);

const version = (of: string): Schema => ({ type: "integer", description: `The ${of}'s \`version\` as last read; one changed since is refused.` });
const taskId = str("The task's id.");
const projectId = str("The project's id.");
const links: Schema = {
  type: "array",
  description: "Links to things kept elsewhere: a Jira ticket, a pull request, a document.",
  items: object(
    { url: str("An http:// or https:// URL without credentials."), label: maybe("What to call it; left out, a short name is read from the URL, such as ABC-123 or hora#45.") },
    ["url"],
    false,
  ),
};
const tags: Schema = { type: "array", items: { type: "string" }, description: "`name` or `key:value` tags, such as `person:sam`." };
const items: Schema = {
  type: "array",
  description: "The tasks, each with its `version` as last read. All change, or none.",
  items: object({ id: taskId, version: version("task") }, ["id", "version"]),
};
const STATES = ["inbox", "next", "waiting", "later", "done"];

export const OPS: Record<string, Op> = {
  board: {
    description: "The board: projects in priority order, and tasks, each with its id, version, state, Today flag, next action, notes, tags, review date, project and links. Filters are optional, and all given must match.",
    write: false,
    input: object({
      query: maybe("Text in the title, next action, notes, tags or links. A ticket's or pull request's URL finds the tasks linked to it."),
      project: maybe("A project id, or `none` for tasks with no project."),
      tag: maybe("A tag the task carries."),
      state: { type: ["string", "null"], enum: [...STATES, null], description: "One of inbox, next, waiting, later, done." },
    }),
    run: (s, a) => s.board(a),
  },
  task: {
    description: "One task by its id, as `board` lists it.",
    write: false,
    input: object({ id: taskId }, ["id"]),
    run: (s, a) => s.task(a.id),
  },
  projects: {
    description: "The projects in priority order, each with its id, version, target date and repository.",
    write: false,
    input: object({ deleted: { type: ["boolean", "null"], description: "List the deleted projects instead, which project_restore brings back." } }),
    run: (s, a) => s.projects(a),
  },
  task_create: {
    description: "Add a task to Inbox. Search `board` for its link or title first, so that nothing is tracked twice.",
    write: true,
    input: object(
      { title: str("The task's title."), next_action: str("The next physical step, in Markdown."), notes: str("Notes, in Markdown."), links, project_id: maybe("A project id from `projects`, or null for none."), tags },
      ["title"],
    ),
    run: (s, a) => s.createTask(a),
  },
  task_update: {
    description: "Replace a task's fields. Send every field as `task` returns it, with your changes, and its version. To add a link, send the links it has and the new one.",
    write: true,
    input: whole({
      id: taskId,
      version: version("task"),
      title: str("The task's title."),
      next_action: str("The next physical step, in Markdown."),
      notes: str("Notes, in Markdown."),
      state: { type: "string", enum: STATES },
      today: { type: "boolean", description: "Picked for Today; only a Next task can be." },
      waiting_for: maybe("Who or what the task waits on."),
      review_on: maybe("The date (YYYY-MM-DD) to look at it again."),
      links,
      project_id: maybe("A project id from `projects`, or null for none."),
      tags,
    }),
    run: (s, a) => s.updateTask(a),
  },
  task_triage: {
    description: "Move tasks to Next, Later or Done and set or clear their review date. Moving off Next clears Today.",
    write: true,
    input: object({ items, state: { type: "string", enum: ["next", "later", "done"] }, review_on: maybe("The review date (YYYY-MM-DD) to set, or null to clear it.") }, ["items", "state", "review_on"]),
    run: (s, a) => s.triage(a),
  },
  task_assign_project: {
    description: "Choose a project for tasks, or clear it.",
    write: true,
    input: object({ items, project_id: maybe("A project id from `projects`, or null for none.") }, ["items", "project_id"]),
    run: (s, a) => s.assignProject(a),
  },
  project_create: {
    description: "Add a project, last in priority.",
    write: true,
    input: object({ name: str("The project's name."), target_on: maybe("A target date, YYYY-MM-DD."), repo_remote: maybe("The repository its work happens in, as a remote URL.") }, ["name"]),
    run: (s, a) => s.createProject(a),
  },
  project_update: {
    description: "Replace a project's name, target date and repository. Send all of them, with its version.",
    write: true,
    input: whole({ id: projectId, version: version("project"), name: str("The project's name."), target_on: maybe("A target date, YYYY-MM-DD, or null for none."), repo_remote: maybe("Its repository's remote URL, or null for none.") }),
    run: (s, a) => s.updateProject(a),
  },
  project_delete: {
    description: "Delete a project. Its tasks stay, with no project. project_restore undoes it.",
    write: true,
    input: object({ id: projectId, version: version("project") }, ["id", "version"]),
    run: (s, a) => s.deleteProject(a),
  },
  project_restore: {
    description: "Bring back a deleted project, and with it the tasks that had it and weren't given another. `projects` with `deleted` lists them.",
    write: true,
    input: object({ id: projectId, version: version("project") }, ["id", "version"]),
    run: (s, a) => s.restoreProject(a),
  },
  project_order: {
    description: "Set the projects' priority order. List every project once.",
    write: true,
    input: object({ ids: { type: "array", items: { type: "string" }, description: "Every project id, once each, in priority order." } }, ["ids"]),
    run: (s, a) => s.orderProjects(a),
  },
};

export const TOOLS = Object.entries(OPS).map(([name, op]) => ({
  name,
  description: op.description,
  inputSchema: op.input,
  annotations: { readOnlyHint: !op.write, destructiveHint: false },
}));

export async function dispatch(store: Store, name: string, args: unknown): Promise<unknown> {
  const op = Object.hasOwn(OPS, name) ? OPS[name] : undefined;
  if (!op) throw new WorkboardError(404, "not_found", `no operation ${name}`);
  const input = args ?? {};
  check(op.input, input);
  return op.run(store, input);
}
