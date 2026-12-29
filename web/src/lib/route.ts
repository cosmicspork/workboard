// Where the page is: `#/<space>/<view>`, or `#/<space>/task/<id>` for one task.
// The space is always in the address, so a link never opens the wrong board.
import type { State } from './types';

export type View = State | 'morning' | 'projects';
export const VIEWS: { id: View; label: string }[] = [
  { id: 'morning', label: 'Morning' }, { id: 'inbox', label: 'Inbox' }, { id: 'next', label: 'Next' },
  { id: 'waiting', label: 'Waiting' }, { id: 'later', label: 'Later' }, { id: 'done', label: 'Done' },
  { id: 'projects', label: 'Projects' }
];
export interface Route { space: string | null; view: View; task: string | null }

export function readRoute(hash: string): Route {
  const [space, view, id] = hash.replace(/^#\/?/, '').split('/').map(decodeURIComponent);
  const known = VIEWS.find(item => item.id === view)?.id;
  return { space: space || null, view: known ?? 'morning', task: view === 'task' && id ? id : null };
}

export const viewHash = (space: string, view: View) => `#/${encodeURIComponent(space)}/${view}`;
export const taskHash = (space: string, id: string) => `#/${encodeURIComponent(space)}/task/${encodeURIComponent(id)}`;
