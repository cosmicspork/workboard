import type { Board, CreateTask, Project, ProjectFields, Space, State, Task, UpdateTask, VersionedId } from './types';
export type * from './types';

export class ApiError extends Error {
  constructor(public readonly code: string, message: string, public readonly status: number) { super(message); }
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  let response: Response;
  try {
    // Access answers an ended sign-in with a redirect to another site, which
    // a fetch can't follow; it shows up as a redirect, not as a status.
    response = await fetch(path, { redirect: 'manual', ...init });
  } catch {
    throw new ApiError('offline', 'Workboard is not answering. Check your connection.', 0);
  }
  if (response.type === 'opaqueredirect') throw new ApiError('signed_out', 'Your sign-in has ended. Reload the page to sign in again.', 401);
  if (!response.ok) {
    const body = await response.json().catch(() => ({})) as { error?: string; message?: string };
    throw new ApiError(body.error ?? 'internal_error', body.message ?? `Request failed (${response.status})`, response.status);
  }
  return response.json() as Promise<T>;
}

const post = <T>(path: string, body: string) => request<T>(path, { method: 'POST', body, headers: { 'Content-Type': 'application/json' } });

export const spaces = () => request<Space[]>('api/spaces');

/** The operations of one space. Nothing here can name another. */
export function client(space: string) {
  const op = <T>(name: string, args: object = {}) => post<T>(`api/${encodeURIComponent(space)}/ops/${name}`, JSON.stringify(args));
  return {
    board: () => op<Board>('board'),
    create: (input: CreateTask) => op<Task>('task_create', input),
    update: (input: UpdateTask) => op<Task>('task_update', input),
    triage: (items: VersionedId[], state: State, review_on: string | null) => op<Task[]>('task_triage', { items, state, review_on }),
    assignProject: (items: VersionedId[], project_id: string | null) => op<Task[]>('task_assign_project', { items, project_id }),
    deletedProjects: () => op<Project[]>('projects', { deleted: true }),
    createProject: (input: ProjectFields) => op<Project>('project_create', input),
    updateProject: (project: VersionedId, input: ProjectFields) => op<Project>('project_update', { id: project.id, version: project.version, ...input }),
    orderProjects: (ids: string[]) => op<Project[]>('project_order', { ids }),
    deleteProject: ({ id, version }: VersionedId) => op<Project>('project_delete', { id, version }),
    restoreProject: ({ id, version }: VersionedId) => op<Project>('project_restore', { id, version }),
    importBoard: (text: string) => post<{ projects: number; tasks: number }>(`api/${encodeURIComponent(space)}/import`, text)
  };
}
export type Client = ReturnType<typeof client>;
