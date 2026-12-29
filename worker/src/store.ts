// The rules, over D1, for one space. A Store is made for the space the caller
// was let into and names it in every statement, so nothing above it can reach
// another.
//
// D1 has no interactive transactions, so every write is one statement that
// holds its own condition (the version it was made against), or fails.
import { conflict, invalid, notFound } from "./errors";
import { type Link, linkName, matches } from "./links";
import type { BoardQuery, CreateTask, LinkInput, Project, ProjectFields, State, Task, UpdateTask, VersionedId } from "./model";

const MAX_BODY = 16 * 1024;
const MAX_TAGS = 20;
export const MAX_LINKS = 30;

type Bind = string | number | null;

interface TaskRow extends Omit<Task, "today" | "links" | "tags"> {
  today: number;
  links_json: string;
  tags_json: string;
}

// A deleted project is no project, until it is restored.
const TASK_SELECT = `SELECT t.id,t.title,t.next_action,t.notes,t.state,t.today,t.waiting_for,t.review_on,t.links_json,t.tags_json,p.id AS project_id,t.version,t.created_at,t.created_by,t.updated_at,t.updated_by
FROM task t LEFT JOIN project p ON p.space=t.space AND p.id=t.project_id AND p.deleted_at IS NULL WHERE t.space=?1`;
const PROJECT_SELECT = "SELECT id,name,position,target_on,repo_remote,version,created_at,updated_at,updated_by,deleted_at FROM project WHERE space=?1";

function taskFrom({ links_json, tags_json, today, ...row }: TaskRow): Task {
  const links = (JSON.parse(links_json) as Link[]).map((l) => ({ ...l, name: linkName(l) }));
  return { ...row, today: today === 1, links, tags: JSON.parse(tags_json) as string[] };
}

function projectFrom({ deleted_at, ...row }: Omit<Project, "deleted_at"> & { deleted_at: string | null }): Project {
  return deleted_at === null ? row : { ...row, deleted_at };
}

const now = () => new Date().toISOString();

function text(value: string, field: string, max: number): string {
  if ([...value].length > max) throw invalid(`${field} exceeds ${max} characters`);
  return value;
}

/** The text "null" is almost always a client that turned null into a string. */
function given(value: string, field: string, max: number): string {
  if (!value.trim()) throw invalid(`${field} must not be empty`);
  if (value.trim().toLowerCase() === "null") throw invalid(`${field} must not be the text "null"`);
  return text(value, field, max);
}

function date(value: string | null | undefined): string | null {
  if (value === null || value === undefined) return null;
  const at = /^\d{4}-\d{2}-\d{2}$/.test(value) ? new Date(`${value}T00:00:00Z`) : null;
  if (!at || Number.isNaN(at.getTime()) || at.toISOString().slice(0, 10) !== value) {
    throw invalid("date must be a valid YYYY-MM-DD calendar date");
  }
  return value;
}

export function checkLinks(links: LinkInput[]): Link[] {
  if (links.length > MAX_LINKS) throw invalid(`at most ${MAX_LINKS} links are allowed`);
  return links.map((link) => {
    const url = link.url.trim();
    text(url, "link URL", 2048);
    const parsed = URL.canParse(url) ? new URL(url) : null;
    if (!parsed || !/^https?:$/.test(parsed.protocol) || !parsed.hostname || parsed.username || parsed.password) {
      throw invalid("link URL must be absolute HTTP or HTTPS, without credentials");
    }
    return { url, label: text(link.label?.trim() ?? "", "link label", 200) || null };
  });
}

export function normalizeTags(tags: string[]): string[] {
  const found = new Set<string>();
  for (const raw of tags) {
    const tag = raw.trim().toLowerCase();
    if (!tag) continue;
    if (tag.length > 64 || !/^[a-z0-9][a-z0-9._-]*(:[a-z0-9][a-z0-9._-]*)?$/.test(tag)) {
      throw invalid(`tag "${tag}" must be a name or key:value using letters, digits, '.', '_' or '-'`);
    }
    found.add(tag);
  }
  if (found.size > MAX_TAGS) throw invalid(`at most ${MAX_TAGS} tags are allowed`);
  return [...found];
}

/** `https://…`, `ssh://…`, `git://…` or scp-like `user@host:path`. */
function repoRemote(raw: string | null | undefined): string | null {
  const remote = raw?.trim();
  if (!remote) return null;
  if (remote.length <= 2048 && !/\s/.test(remote)) {
    if (/^(https?|ssh|git):\/\//.test(remote)) {
      const url = URL.canParse(remote) ? new URL(remote) : null;
      if (url?.password) throw invalid("A repository URL must not carry a password.");
      if (url?.hostname && url.pathname.replaceAll("/", "")) return remote;
    } else if (!remote.includes("://") && /^[^:]+:.+$/.test(remote)) {
      return remote;
    }
  }
  throw invalid("A repository is its remote URL, such as https://github.com/org/repo.git or git@github.com:org/repo.git.");
}

function selection(items: VersionedId[]): string {
  if (items.length > 200) throw invalid("at most 200 tasks may be changed at once");
  if (new Set(items.map((i) => i.id)).size !== items.length) throw invalid("duplicate task in selection");
  return JSON.stringify(items.map(({ id, version }) => ({ id, version })));
}

export class Store {
  constructor(
    private readonly db: D1Database,
    readonly space: string,
    /** Who is writing: `operator`, or `agent:<name>`. */
    private readonly by: string,
  ) {}

  /** A statement whose ?1 is the space. */
  private sql(query: string, ...binds: Bind[]): D1PreparedStatement {
    return this.db.prepare(query).bind(this.space, ...binds);
  }

  // ---- Reads ----------------------------------------------------------------

  private async tasks(where = "", ...binds: Bind[]): Promise<Task[]> {
    const { results } = await this.sql(`${TASK_SELECT} ${where} ORDER BY t.created_at,t.id`, ...binds).all<TaskRow>();
    return results.map(taskFrom);
  }

  async board(query: BoardQuery) {
    const [projects, tasks] = await Promise.all([this.projects({}), this.tasks()]);
    const tag = query.tag?.trim().toLowerCase();
    return {
      space: this.space,
      projects,
      tasks: tasks.filter(
        (t) =>
          (!query.project || (query.project === "none" ? t.project_id === null : t.project_id === query.project)) &&
          (!tag || t.tags.includes(tag)) &&
          (!query.state || t.state === query.state) &&
          matches(t, query.query ?? ""),
      ),
    };
  }

  async task(id: string): Promise<Task> {
    const [task] = await this.tasks("AND t.id=?2", id);
    if (!task) throw notFound();
    return task;
  }

  private async tasksById(items: VersionedId[]): Promise<Task[]> {
    const found = await this.tasks("AND t.id IN (SELECT value FROM json_each(?2))", JSON.stringify(items.map((i) => i.id)));
    const byId = new Map(found.map((t) => [t.id, t]));
    return items.map((i) => {
      const task = byId.get(i.id);
      if (!task) throw notFound();
      return task;
    });
  }

  async projects(query: { deleted?: boolean | null }): Promise<Project[]> {
    const which = query.deleted ? "AND deleted_at IS NOT NULL ORDER BY deleted_at DESC" : "AND deleted_at IS NULL ORDER BY position,id";
    const { results } = await this.sql(`${PROJECT_SELECT} ${which}`).all<Parameters<typeof projectFrom>[0]>();
    return results.map(projectFrom);
  }

  private async project(id: string): Promise<Project> {
    const row = await this.sql(`${PROJECT_SELECT} AND id=?2`, id).first<Parameters<typeof projectFrom>[0]>();
    if (!row) throw notFound();
    return projectFrom(row);
  }

  // ---- Tasks ----------------------------------------------------------------

  private async chosenProject(id: string | null | undefined): Promise<string | null> {
    if (id === null || id === undefined) return null;
    const live = await this.sql("SELECT 1 AS ok FROM project WHERE space=?1 AND id=?2 AND deleted_at IS NULL", id).first();
    if (!live) throw invalid("project does not exist");
    return id;
  }

  async createTask(input: CreateTask): Promise<Task> {
    const id = crypto.randomUUID();
    await this.sql(
      "INSERT INTO task(space,id,title,next_action,notes,state,links_json,tags_json,project_id,created_at,created_by,updated_at,updated_by) VALUES(?1,?2,?3,?4,?5,'inbox',?6,?7,?8,?9,?10,?9,?10)",
      id, given(input.title, "title", 500), text(input.next_action ?? "", "next action", MAX_BODY), text(input.notes ?? "", "notes", MAX_BODY),
      JSON.stringify(checkLinks(input.links ?? [])), JSON.stringify(normalizeTags(input.tags ?? [])), await this.chosenProject(input.project_id), now(), this.by,
    ).run();
    return this.task(id);
  }

  async updateTask(input: UpdateTask): Promise<Task> {
    if (input.today && input.state !== "next") throw invalid("Today is only valid for Next tasks");
    // A task whose project was deleted reads as having none. Saved that way it
    // still keeps the project, for when it is restored.
    const { meta } = await this.sql(
      `UPDATE task SET title=?4,next_action=?5,notes=?6,state=?7,today=?8,waiting_for=?9,review_on=?10,links_json=?11,tags_json=?12,
       project_id=COALESCE(?13,(SELECT id FROM project p WHERE p.space=?1 AND p.id=task.project_id AND p.deleted_at IS NOT NULL)),
       updated_at=?14,updated_by=?15,version=version+1 WHERE space=?1 AND id=?2 AND version=?3`,
      input.id, input.version, given(input.title, "title", 500), text(input.next_action, "next action", MAX_BODY), text(input.notes, "notes", MAX_BODY),
      input.state, input.today ? 1 : 0, input.waiting_for === null ? null : given(input.waiting_for, "waiting for", 500), date(input.review_on),
      JSON.stringify(checkLinks(input.links)), JSON.stringify(normalizeTags(input.tags)), await this.chosenProject(input.project_id), now(), this.by,
    ).run();
    const task = await this.task(input.id);
    if (meta.changes === 0) throw conflict();
    return task;
  }

  /**
   * One change to several tasks, all or none: the statement touches nothing
   * unless every task is still at the version given for it. ?2 is the list.
   */
  private async changeAll(items: VersionedId[], set: string, ...binds: Bind[]): Promise<Task[]> {
    const list = selection(items);
    if (items.length === 0) return [];
    const { meta } = await this.sql(
      `UPDATE task SET ${set},updated_at=?3,updated_by=?4,version=version+1 WHERE space=?1 AND id IN (SELECT value->>'id' FROM json_each(?2))
       AND (SELECT count(*) FROM json_each(?2) j JOIN task t ON t.space=?1 AND t.id=j.value->>'id' AND t.version=j.value->>'version')=json_array_length(?2)`,
      list, now(), this.by, ...binds,
    ).run();
    const tasks = await this.tasksById(items);
    if (meta.changes === 0) throw conflict();
    return tasks;
  }

  triage(input: { items: VersionedId[]; state: State; review_on: string | null }): Promise<Task[]> {
    return this.changeAll(input.items, "state=?5,today=CASE WHEN ?5='next' THEN today ELSE 0 END,review_on=?6", input.state, date(input.review_on));
  }

  async assignProject(input: { items: VersionedId[]; project_id: string | null }): Promise<Task[]> {
    return this.changeAll(input.items, "project_id=?5", await this.chosenProject(input.project_id));
  }

  // ---- Projects -------------------------------------------------------------

  /** Runs a project write, naming the clash when its name is taken. */
  private async writeProject(name: string, statement: D1PreparedStatement): Promise<number> {
    try {
      return (await statement.run()).meta.changes;
    } catch (e) {
      if (String(e).includes("project_name") || String(e).includes("project.name")) throw invalid(`a project named ${name} already exists`);
      throw e;
    }
  }

  async createProject(input: ProjectFields): Promise<Project> {
    const id = crypto.randomUUID();
    const name = given(input.name, "project name", 200).trim();
    await this.writeProject(name, this.sql(
      "INSERT INTO project(space,id,name,position,target_on,repo_remote,created_at,updated_at,updated_by) SELECT ?1,?2,?3,COALESCE(MAX(position),0)+1,?4,?5,?6,?6,?7 FROM project WHERE space=?1",
      id, name, date(input.target_on), repoRemote(input.repo_remote), now(), this.by,
    ));
    return this.project(id);
  }

  async updateProject(input: VersionedId & Required<ProjectFields>): Promise<Project> {
    const name = given(input.name, "project name", 200).trim();
    const changed = await this.writeProject(name, this.sql(
      "UPDATE project SET name=?4,target_on=?5,repo_remote=?6,updated_at=?7,updated_by=?8,version=version+1 WHERE space=?1 AND id=?2 AND version=?3 AND deleted_at IS NULL",
      input.id, input.version, name, date(input.target_on), repoRemote(input.repo_remote), now(), this.by,
    ));
    const project = await this.project(input.id);
    if (project.deleted_at) throw notFound();
    if (!changed) throw conflict();
    return project;
  }

  /** Hides a project. Its tasks have none until it is restored or they are given another. */
  async deleteProject(input: VersionedId): Promise<Project> {
    const { meta } = await this.sql(
      "UPDATE project SET deleted_at=?4,updated_at=?4,updated_by=?5,version=version+1 WHERE space=?1 AND id=?2 AND version=?3 AND deleted_at IS NULL",
      input.id, input.version, now(), this.by,
    ).run();
    const project = await this.project(input.id);
    if (!meta.changes) throw project.deleted_at ? notFound() : conflict();
    return project;
  }

  async restoreProject(input: VersionedId): Promise<Project> {
    const before = await this.project(input.id);
    if (!before.deleted_at) throw invalid("this project is not deleted");
    const changed = await this.writeProject(before.name, this.sql(
      "UPDATE project SET deleted_at=NULL,updated_at=?4,updated_by=?5,version=version+1 WHERE space=?1 AND id=?2 AND version=?3 AND deleted_at IS NOT NULL",
      input.id, input.version, now(), this.by,
    ));
    if (!changed) throw conflict();
    return this.project(input.id);
  }

  async orderProjects(input: { ids: string[] }): Promise<Project[]> {
    const list = JSON.stringify(input.ids);
    const { meta } = await this.sql(
      `UPDATE project SET position=(SELECT key+1 FROM json_each(?2) WHERE value=project.id),updated_at=?3 WHERE space=?1 AND deleted_at IS NULL
       AND (SELECT count(*) FROM project WHERE space=?1 AND deleted_at IS NULL)=json_array_length(?2)
       AND (SELECT count(DISTINCT p.id) FROM json_each(?2) j JOIN project p ON p.space=?1 AND p.id=j.value AND p.deleted_at IS NULL)=json_array_length(?2)`,
      list, now(),
    ).run();
    const projects = await this.projects({});
    if (!meta.changes && (projects.length || input.ids.length)) throw invalid("project order must list every project exactly once");
    return projects;
  }

  // ---- Import ---------------------------------------------------------------

  /** What `workboard export --json` wrote, into an empty space, whole or not at all. */
  async importBoard(input: unknown): Promise<{ projects: number; tasks: number }> {
    const data = (typeof input === "object" && input !== null ? input : {}) as { format?: unknown; projects?: Project[]; tasks?: Task[] };
    if (data.format !== "workboard-board-1" || !Array.isArray(data.projects) || !Array.isArray(data.tasks)) {
      throw invalid("this is not a file `workboard export --json` wrote");
    }
    const held = await this.sql("SELECT (SELECT count(*) FROM task WHERE space=?1)+(SELECT count(*) FROM project WHERE space=?1) AS n").first<number>("n");
    if (held) throw invalid(`the ${this.space} space already holds tasks or projects; an import only goes into an empty one`);
    const statements = data.projects.map((p) =>
      this.sql(
        "INSERT INTO project(space,id,name,position,target_on,repo_remote,version,created_at,updated_at,updated_by) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        p.id, p.name, p.position, date(p.target_on), repoRemote(p.repo_remote), p.version, p.created_at, p.updated_at, this.by,
      ),
    );
    // 100 to a statement, which keeps the statements few and each value small.
    const rows = data.tasks.map((t) => ({ ...t, title: given(t.title, "title", 500), review_on: date(t.review_on), today: t.today ? 1 : 0, links: checkLinks(t.links), tags: normalizeTags(t.tags) }));
    for (let i = 0; i < rows.length; i += 100) {
      statements.push(this.sql(
        `INSERT INTO task(space,id,title,next_action,notes,state,today,waiting_for,review_on,links_json,tags_json,project_id,version,created_at,created_by,updated_at,updated_by)
         SELECT ?1,value->>'id',value->>'title',value->>'next_action',value->>'notes',value->>'state',value->>'today',value->>'waiting_for',value->>'review_on',value->'links',value->'tags',value->>'project_id',value->>'version',value->>'created_at',?3,value->>'updated_at',?3 FROM json_each(?2)`,
        JSON.stringify(rows.slice(i, i + 100)), this.by,
      ));
    }
    if (statements.length) await this.db.batch(statements);
    return { projects: data.projects.length, tasks: rows.length };
  }
}
