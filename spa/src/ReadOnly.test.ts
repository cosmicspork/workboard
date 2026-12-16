import { afterEach, expect, test } from 'bun:test';
import { flushSync, mount, unmount } from 'svelte';
import ProjectsPanel from './ProjectsPanel.svelte';
import TaskEditor from './TaskEditor.svelte';
import type { Project, Task } from './lib/api';

// On a read copy the server refuses every page write, so the editor and the
// Projects panel render no control that would only fail after it is used.

const task: Task = {
  id: 'task-1', jira_issue_id: null, title_override: null, title: 'Ship it', next_action: 'Write the notes', notes: '',
  state: 'next', today: true, waiting_for: null, review_on: null, links: [{ label: 'Spec', url: 'https://example.com/spec' }],
  created_at: '2026-12-01T00:00:00Z', updated_at: '2026-12-01T00:00:00Z', version: 1, jira: null,
  project_id: null, effective_project_id: null, project_source: null, tags: [], jira_tags: [], tracon: null
};
const project: Project = {
  id: 'p1', name: 'Platform', position: 0, target_on: null, jira_keys: [], created_at: '', updated_at: '', version: 1, repo_remote: null
};

let target: HTMLElement;
let mounted: Record<string, unknown> | undefined;

afterEach(() => {
  if (mounted) unmount(mounted);
  mounted = undefined;
  target?.remove();
});

function host() {
  target = document.createElement('div');
  document.body.append(target);
  return target;
}

const labels = () => [...target.querySelectorAll('button')].map(b => b.textContent?.trim());
const nothing = async () => {};

function editor(readOnly: boolean) {
  mounted = mount(TaskEditor, { target: host(), props: { task, readOnly, tracon: true, projects: [project], onSave: nothing, onCancel: () => {}, onReload: async () => task } });
  flushSync();
}

function panel(readOnly: boolean) {
  mounted = mount(ProjectsPanel, { target: host(), props: { readOnly, projects: [project], counts: {}, onCreate: nothing, onUpdate: async () => project, onSetRepo: async () => project, onMove: nothing, onDelete: nothing } });
  flushSync();
}

test('a read-only task editor is a view with Close only', () => {
  editor(true);
  const shown = labels();
  for (const label of ['Save changes', 'Add link', 'Remove', 'Start in Tracon', 'Link', 'Cancel']) expect(shown).not.toContain(label);
  expect(shown).toContain('Close');
  expect(shown).toContain('Copy');
  for (const field of target.querySelectorAll('input:not([type=checkbox]), textarea')) expect((field as HTMLInputElement).readOnly).toBe(true);
  for (const field of target.querySelectorAll('input[type=checkbox], select')) expect((field as HTMLInputElement).disabled).toBe(true);
});

test('the owner\'s task editor keeps its controls', () => {
  editor(false);
  const shown = labels();
  for (const label of ['Save changes', 'Add link', 'Start in Tracon', 'Cancel']) expect(shown).toContain(label);
});

test('a read-only Projects panel shows names with no add, edit, move or delete', () => {
  panel(true);
  expect(target.querySelector('form')).toBeNull();
  expect(target.querySelector('button')).toBeNull();
  expect(target.textContent).toContain('Platform');
});

test('the owner\'s Projects panel keeps its controls', () => {
  panel(false);
  expect(target.querySelector('form.project-add')).not.toBeNull();
  expect(target.querySelectorAll('button').length).toBeGreaterThan(3);
});
