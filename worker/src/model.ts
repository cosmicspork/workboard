import type { Link } from "./links";

export type State = "inbox" | "next" | "waiting" | "later" | "done";

export interface Task {
  id: string;
  title: string;
  next_action: string;
  notes: string;
  state: State;
  today: boolean;
  waiting_for: string | null;
  review_on: string | null;
  links: (Link & { name: string })[];
  /** Null too when the project was deleted. */
  project_id: string | null;
  tags: string[];
  version: number;
  created_at: string;
  created_by: string;
  updated_at: string;
  updated_by: string;
}

export interface Project {
  id: string;
  name: string;
  position: number;
  target_on: string | null;
  repo_remote: string | null;
  version: number;
  created_at: string;
  updated_at: string;
  updated_by: string;
  deleted_at?: string;
}

export interface VersionedId {
  id: string;
  version: number;
}

export interface LinkInput {
  url: string;
  label?: string | null;
}

export interface CreateTask {
  title: string;
  next_action?: string;
  notes?: string;
  links?: LinkInput[];
  project_id?: string | null;
  tags?: string[];
}

export interface UpdateTask extends VersionedId {
  title: string;
  next_action: string;
  notes: string;
  state: State;
  today: boolean;
  waiting_for: string | null;
  review_on: string | null;
  links: LinkInput[];
  project_id: string | null;
  tags: string[];
}

export interface ProjectFields {
  name: string;
  target_on?: string | null;
  repo_remote?: string | null;
}

export interface BoardQuery {
  project?: string | null;
  tag?: string | null;
  state?: State | null;
  query?: string | null;
}
