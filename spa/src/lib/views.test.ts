import { describe, expect, test } from 'bun:test';
import type { Project, Stage, Task, TraconLink, TraconSync } from './api';
import { age, filterTasks, groupByProject, isReviewDue, rowTone, knownTags, openCountsByProject, parseTags, reviewDueTasks, todayTasks, traconFailing, traconStatusText, UNASSIGNED } from './views';

function task(id: string, state: Task['state'], review_on: string | null, today = false): Task {
  return {
    id, jira_issue_id: null, title_override: id, title: id, next_action: '', notes: '', state, today,
    waiting_for: null, review_on, links: [], created_at: `2026-01-0${id === 'first' ? 1 : 2}T00:00:00Z`,
    updated_at: '', version: 1, jira: null, project_id: null, effective_project_id: null, project_source: null,
    tags: [], jira_tags: [], tracon: null
  };
}

describe('date-driven morning views', () => {
  test('includes due today and overdue, but not tomorrow', () => {
    const due = task('due', 'waiting', '2026-03-14');
    const overdue = task('old', 'later', '2026-03-13');
    const tomorrow = task('future', 'waiting', '2026-03-15');
    expect(isReviewDue(due, '2026-03-14')).toBe(true);
    expect(reviewDueTasks([tomorrow, due, overdue], '2026-03-14').map(item => item.id)).toEqual(['old', 'due']);
  });

  test('Done is never due and Today contains only selected Next tasks', () => {
    const done = task('done', 'done', '2026-03-10', true);
    const waiting = task('waiting', 'waiting', '2026-03-10', true);
    const selected = task('first', 'next', null, true);
    const unselected = task('next', 'next', null);
    expect(isReviewDue(done, '2026-03-14')).toBe(false);
    expect(todayTasks([done, unselected, waiting, selected]).map(item => item.id)).toEqual(['first']);
  });
});


function project(id: string, position: number): Project {
  return { id, name: id, position, target_on: null, jira_keys: [], created_at: '', updated_at: '', version: 1, repo_remote: null };
}
function inProject(id: string, projectId: string | null, tags: string[] = [], jiraTags: string[] = []): Task {
  return { ...task(id, 'next', null), effective_project_id: projectId, tags, jira_tags: jiraTags };
}

describe('projects and tags', () => {
  test('groups follow project position with unassigned work last and empty groups dropped', () => {
    const groups = groupByProject(
      [inProject('a', 'second'), inProject('b', null), inProject('c', 'first'), inProject('d', 'deleted')],
      [project('second', 2), project('first', 1), project('empty', 3)]
    );
    expect(groups.map(group => group.project?.id ?? 'none')).toEqual(['first', 'second', 'none']);
    expect(groups[2].tasks.map(item => item.id)).toEqual(['b', 'd']);
  });

  test('tag filters combine with AND across user and Jira tags', () => {
    const tasks = [
      inProject('both', 'p', ['person:sam'], ['jira:app']),
      inProject('sam', 'p', ['person:sam']),
      inProject('app', null, [], ['jira:app'])
    ];
    expect(filterTasks(tasks, { query: '', projectId: '', tags: ['person:sam', 'jira:app'], tracon: '' }).map(item => item.id)).toEqual(['both']);
    expect(filterTasks(tasks, { query: '', projectId: UNASSIGNED, tags: [], tracon: '' }).map(item => item.id)).toEqual(['app']);
    expect(filterTasks(tasks, { query: '', projectId: 'p', tags: [], tracon: '' }).map(item => item.id)).toEqual(['both', 'sam']);
  });

  test('search covers notes and tags', () => {
    const noted = { ...inProject('noted', null), notes: 'Ask about the Cribl pipeline' };
    const tagged = inProject('tagged', null, ['repo:gateway']);
    expect(filterTasks([noted, tagged], { query: 'cribl', projectId: '', tags: [], tracon: '' }).map(item => item.id)).toEqual(['noted']);
    expect(filterTasks([noted, tagged], { query: 'gateway', projectId: '', tags: [], tracon: '' }).map(item => item.id)).toEqual(['tagged']);
  });

  test('tag parsing, known tags, and open counts', () => {
    expect(parseTags(' Person:Sam, kind:ops kind:ops ')).toEqual(['person:sam', 'kind:ops']);
    expect(knownTags([inProject('a', null, ['b'], ['a']), inProject('c', null, ['b'])])).toEqual(['a', 'b']);
    const done = { ...inProject('done', 'p'), state: 'done' as const };
    expect(openCountsByProject([inProject('a', 'p'), done, inProject('b', null)])).toEqual({ p: 1 });
  });
});

describe('Tracon filters', () => {
  const link = (stage: Stage): TraconLink => ({
    work_id: 'abc123', created: true, stage, title: null, state: null, change_state: null,
    change_url: null, holder: null, phase: null, synced_at: null
  });
  test('In Tracon keeps linked tasks; Merged, not done keeps merged items on open tasks', () => {
    const plain = task('plain', 'next', null);
    const ready = { ...task('ready', 'next', null), tracon: link('ready') };
    const merged = { ...task('merged', 'next', null), tracon: link('merged') };
    const closedOut = { ...task('closed-out', 'done', null), tracon: link('merged') };
    const all = [plain, ready, merged, closedOut];
    const by = (tracon: '' | 'linked' | 'merged_open') => filterTasks(all, { query: '', projectId: '', tags: [], tracon }).map(item => item.id);
    expect(by('')).toEqual(['plain', 'ready', 'merged', 'closed-out']);
    expect(by('linked')).toEqual(['ready', 'merged', 'closed-out']);
    expect(by('merged_open')).toEqual(['merged']);
  });
});

describe('queue rows', () => {
  test('a due review is amber, linked work in hand is the accent, set-aside work is quiet', () => {
    expect(rowTone(task('w', 'waiting', '2026-03-14'), '2026-03-14')).toBe('wait');
    expect(rowTone(task('w', 'waiting', '2026-03-15'), '2026-03-14')).toBe('dim');
    expect(rowTone(task('l', 'later', null), '2026-03-14')).toBe('dim');
    expect(rowTone(task('d', 'done', null), '2026-03-14')).toBe('ok');
    expect(rowTone(task('n', 'next', null, true), '2026-03-14')).toBe('none');
    const linked = { ...task('t', 'next', null), tracon: { stage: 'executing' } as TraconLink };
    expect(rowTone(linked, '2026-03-14')).toBe('run');
  });
  test('age reads as a short lead', () => {
    const now = Date.parse('2026-03-14T12:00:00Z');
    expect(age('2026-03-14T11:55:00Z', now)).toBe('5m');
    expect(age('2026-03-14T02:00:00Z', now)).toBe('10h');
    expect(age('2026-03-11T12:00:00Z', now)).toBe('3d');
    expect(age('2026-01-01T12:00:00Z', now)).toBe('10w');
    expect(age('not a date', now)).toBe('');
  });
});

describe('traconStatusText', () => {
  const now = Date.parse('2026-12-16T12:00:00Z');
  const sync = (over: Partial<TraconSync>): TraconSync => ({
    available: true, last_attempt_at: null, last_success_at: '2026-12-16T11:00:00Z', error_code: null, error_message: null,
    following: 'live', follow_error: null, ...over
  });

  test('live says nothing', () => {
    expect(traconStatusText(sync({}), now)).toBeNull();
    expect(traconFailing(sync({}))).toBe(false);
  });
  test('a failed refresh shows even while live', () => {
    expect(traconStatusText(sync({ error_code: 'tracon_unreachable' }), now)).toBe('last refresh failed');
    expect(traconFailing(sync({ error_code: 'tracon_unreachable' }))).toBe(true);
  });
  test('retrying reads reconnecting', () => {
    expect(traconStatusText(sync({ following: 'retrying' }), now)).toBe('reconnecting…');
    expect(traconFailing(sync({ following: 'retrying' }))).toBe(true);
  });
  test('unsupported gives the age of the last refresh', () => {
    expect(traconStatusText(sync({ following: 'unsupported' }), now)).toBe(`${age('2026-12-16T11:00:00Z', now)} ago`);
    expect(traconStatusText(sync({ following: 'unsupported', last_success_at: null }), now)).toBe('not refreshed yet');
    expect(traconFailing(sync({ following: 'unsupported' }))).toBe(false);
  });
  test('not following yet reads like unsupported', () => {
    expect(traconStatusText(sync({ following: null }), now)).toBe(`${age('2026-12-16T11:00:00Z', now)} ago`);
    expect(traconStatusText(sync({ following: null, last_success_at: null }), now)).toBe('not refreshed yet');
  });
});
