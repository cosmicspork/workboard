// The Worker's own types, so the page can't disagree with it.
import type { CreateTask as Create, Project, Task, UpdateTask as Update, State, VersionedId } from '../../../worker/src/model';
export type { Project, State, Task, VersionedId };
export type CreateTask = Create;
export type UpdateTask = Update;
export interface ProjectFields { name: string; target_on: string | null; repo_remote: string | null }
export interface Board { space: string; projects: Project[]; tasks: Task[] }
export interface Space { id: string; label: string; tracon: string | null }
