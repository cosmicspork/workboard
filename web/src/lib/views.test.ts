import { describe, expect, test } from 'bun:test';
import { readRoute, taskHash, viewHash } from './route';
import type { Project, Task } from './types';
import { age, filterTasks, groupByProject, isReviewDue, knownTags, laneTasks, localToday, openCountsByProject, parseTags, reviewDueTasks, rowTone, todayTasks, UNASSIGNED } from './views';

function task(id: string, more: Partial<Task> = {}): Task {
  return {
    id, title: id, next_action: '', notes: '', state: 'next', today: false, waiting_for: null, review_on: null, links: [],
    project_id: null, tags: [], version: 1, created_at: '2026-01-01T00:00:00Z', created_by: 'operator', updated_at: '', updated_by: 'operator', ...more
  };
}
const project = (id: string, position: number): Project => ({ id, name: id, position, target_on: null, repo_remote: null, version: 1, created_at: '', updated_at: '', updated_by: '' });
const ids = (tasks: Task[]) => tasks.map(item => item.id);

describe('views', () => {
  test('a review is due today or overdue, only for work set aside', () => {
    const due = task('due', { state: 'waiting', review_on: '2026-03-14' });
    const old = task('old', { state: 'later', review_on: '2026-03-13' });
    const future = task('future', { state: 'waiting', review_on: '2026-03-15' });
    expect(ids(reviewDueTasks([future, due, old], '2026-03-14'))).toEqual(['old', 'due']);
    expect(isReviewDue(task('done', { state: 'done', review_on: '2026-03-10' }), '2026-03-14')).toBe(false);
    expect([rowTone(due, '2026-03-14'), rowTone(future, '2026-03-14'), rowTone(task('x', { state: 'done' }), '2026-03-14')]).toEqual(['wait', 'dim', 'ok']);
  });

  test('Today holds only picked Next tasks, and lanes go oldest first', () => {
    const newer = task('newer', { today: true, created_at: '2026-01-02T00:00:00Z' });
    expect(ids(todayTasks([newer, task('not'), task('a', { today: true })]))).toEqual(['a', 'newer']);
    expect(ids(laneTasks([task('b', { state: 'inbox', created_at: '2026-01-02T00:00:00Z' }), task('a', { state: 'inbox' })], 'inbox'))).toEqual(['a', 'b']);
  });

  test('groups follow the projects\' order, with unassigned work last', () => {
    const groups = groupByProject([task('a', { project_id: 'second' }), task('b'), task('c', { project_id: 'first' })], [project('second', 2), project('first', 1), project('empty', 3)]);
    expect(groups.map(group => group.project?.id ?? 'none')).toEqual(['first', 'second', 'none']);
    expect(openCountsByProject([task('a', { project_id: 'p' }), task('b', { project_id: 'p', state: 'done' })])).toEqual({ p: 1 });
  });

  test('filters combine, and a pasted ticket finds its task', () => {
    const link = { url: 'https://x.atlassian.net/browse/ABC-12', label: null, name: 'ABC-12' };
    const tasks = [task('both', { project_id: 'p', tags: ['person:sam', 'ops'], links: [link] }), task('sam', { project_id: 'p', tags: ['person:sam'] }), task('ops', { tags: ['ops'] })];
    const none = { query: '', projectId: '', tags: [] };
    expect(ids(filterTasks(tasks, { ...none, tags: ['person:sam', 'ops'] }))).toEqual(['both']);
    expect(ids(filterTasks(tasks, { ...none, projectId: UNASSIGNED }))).toEqual(['ops']);
    expect(ids(filterTasks(tasks, { ...none, query: 'https://x.atlassian.net/browse/ABC-12?a=b' }))).toEqual(['both']);
    expect(knownTags(tasks)).toEqual(['ops', 'person:sam']);
    expect(parseTags('Person:Sam, ops ops')).toEqual(['person:sam', 'ops']);
  });

  test('ages and dates read as they are here', () => {
    expect(age('2026-01-01T00:00:00Z', Date.parse('2026-01-03T00:00:00Z'))).toBe('2d');
    expect(localToday(new Date(2026, 0, 5, 23, 59))).toBe('2026-01-05');
  });
});

describe('addresses', () => {
  test('name the space, and a view or a task in it', () => {
    expect(readRoute(viewHash('work', 'next'))).toEqual({ space: 'work', view: 'next', task: null });
    expect(readRoute(taskHash('work', 'id-1'))).toEqual({ space: 'work', view: 'morning', task: 'id-1' });
    expect(readRoute('')).toEqual({ space: null, view: 'morning', task: null });
    expect(readRoute('#/work/nonsense').view).toBe('morning');
  });
});
