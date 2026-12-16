<script lang="ts">
  import { onMount } from 'svelte';
  import FilterBar from './FilterBar.svelte';
  import ProjectsPanel from './ProjectsPanel.svelte';
  import TaskEditor from './TaskEditor.svelte';
  import TaskRow from './TaskRow.svelte';
  import { api, ApiError, refreshErrorText, type Board, type CreateTask, type Project, type ProjectInput, type State, type Task, type UpdateTask } from './lib/api';
  import { framed } from '@tracon/ui';
  import { Banner, Empty, SectionHeader, SectionNav } from '@tracon/ui/svelte';
  import { age, filterTasks, groupByProject, inboxTasks, knownTags, laneTasks, navigationCounts, openCountsByProject, parseTags, reviewDueTasks, todayTasks, type Filter } from './lib/views';

  type View = State | 'morning' | 'projects';
  const FILTER_KEY = 'workboard.filter';
  const lanes: { id: View; label: string }[] = [
    { id: 'morning', label: 'Morning' }, { id: 'inbox', label: 'Inbox' }, { id: 'next', label: 'Next' },
    { id: 'waiting', label: 'Waiting' }, { id: 'later', label: 'Later' }, { id: 'done', label: 'Done' },
    { id: 'projects', label: 'Projects' }
  ];
  const grouped: View[] = ['next', 'waiting', 'later'];
  let board = $state<Board | null>(null);
  let view = $state<View>('morning');
  let loading = $state(true);
  let loadError = $state('');
  let refreshBusy = $state(false);
  let filter = $state<Filter>(loadFilter());
  let selected = $state<string[]>([]);
  let reviewDate = $state('');
  let assignTarget = $state('');
  let editorTask = $state<Task | null>(null);
  let showAdd = $state(false);
  let addTitle = $state('');
  let addAction = $state('');
  let addNotes = $state('');
  let addLinkLabel = $state('');
  let addLinkUrl = $state('');
  let addProject = $state('');
  let addTags = $state('');
  let addError = $state('');
  let mutationError = $state('');
  let adding = $state(false);

  function loadFilter(): Filter {
    const empty: Filter = { query: '', projectId: '', tags: [], tracon: '' };
    try {
      const saved = JSON.parse(localStorage.getItem(FILTER_KEY) ?? 'null') as Partial<Filter> | null;
      if (!saved) return empty;
      const tracon = saved.tracon === 'linked' || saved.tracon === 'merged_open' ? saved.tracon : '';
      return { query: typeof saved.query === 'string' ? saved.query : '', projectId: typeof saved.projectId === 'string' ? saved.projectId : '', tags: Array.isArray(saved.tags) ? saved.tags.filter(tag => typeof tag === 'string') : [], tracon };
    } catch { return empty; }
  }
  $effect(() => {
    const snapshot = JSON.stringify(filter);
    try { localStorage.setItem(FILTER_KEY, snapshot); } catch { /* storage may be unavailable; the filter still works for this visit */ }
  });

  function readHash() {
    const value = location.hash.replace(/^#\/?/, '') as View;
    view = lanes.some(lane => lane.id === value) ? value : 'morning';
    selected = [];
  }
  async function loadBoard(showSpinner = false) {
    if (showSpinner) loading = true;
    try {
      board = await api.board();
      loadError = '';
    } catch (error) {
      loadError = error instanceof Error ? error.message : 'Could not load the board.';
    } finally { loading = false; }
  }
  function counts() {
    const base = board ? navigationCounts(board) : { inbox: 0, next: 0, waiting: 0, later: 0, done: 0 };
    return { ...base, morning: 0, projects: board?.projects.length ?? 0 };
  }
  function projects(): Project[] { return board?.projects ?? []; }
  function rank(project: Project) { return projects().findIndex(item => item.id === project.id) + 1; }
  function projectName(task: Task) { return projects().find(project => project.id === task.effective_project_id)?.name ?? null; }
  function filterActive() { return Boolean(filter.query || filter.projectId || filter.tags.length || filter.tracon); }
  function addTagFilter(tag: string) { if (!filter.tags.includes(tag)) filter.tags = [...filter.tags, tag]; }
  async function reloadConflict(id: string) {
    await loadBoard();
    return board?.tasks.find(task => task.id === id);
  }
  function filtered(tasks: Task[]) { return filterTasks(tasks, filter); }
  function toggleSelected(id: string) { selected = selected.includes(id) ? selected.filter(item => item !== id) : [...selected, id]; }
  function toggleAll(items: Task[]) { selected = selected.length === items.length ? [] : items.map(task => task.id); }
  function selectedVisible(items: Task[]) { return items.filter(task => selected.includes(task.id)); }
  async function mutate<T>(operation: () => Promise<T>) {
    mutationError = '';
    const result = await operation();
    await loadBoard();
    return result;
  }
  async function saveEdit(input: UpdateTask) {
    if (!editorTask) return;
    await mutate(() => api.update(editorTask!.id, input));
    editorTask = null;
  }
  async function saveNew(event: SubmitEvent) {
    event.preventDefault();
    addError = '';
    adding = true;
    const links = addLinkUrl.trim() ? [{ label: addLinkLabel.trim() || addLinkUrl.trim(), url: addLinkUrl.trim() }] : [];
    const input: CreateTask = { title: addTitle, next_action: addAction, notes: addNotes, links, project_id: addProject || null, tags: parseTags(addTags) };
    try {
      await mutate(() => api.create(input));
      addTitle = ''; addAction = ''; addNotes = ''; addLinkLabel = ''; addLinkUrl = ''; addProject = ''; addTags = '';
      showAdd = false;
    } catch (error) {
      addError = error instanceof Error ? error.message : 'Could not create task.';
    } finally { adding = false; }
  }
  async function bulk(state: 'next' | 'later' | 'done') {
    if (!board) return;
    const visibleItems = selectedVisible(inboxVisible());
    if (!visibleItems.length) return;
    mutationError = '';
    try {
      await mutate(() => api.triage({
        items: visibleItems.map(task => ({ id: task.id, version: task.version })),
        state,
        review_on: state === 'later' ? (reviewDate || null) : null
      }));
      selected = []; reviewDate = '';
    } catch (error) { mutationError = error instanceof Error ? error.message : 'Bulk update failed.'; }
  }
  async function bulkAssign() {
    const visibleItems = selectedVisible(inboxVisible());
    if (!visibleItems.length) return;
    mutationError = '';
    try {
      await mutate(() => api.assignProject(visibleItems.map(task => ({ id: task.id, version: task.version })), assignTarget || null));
      selected = [];
    } catch (error) { mutationError = error instanceof Error ? error.message : 'Could not assign the project.'; }
  }
  async function projectAction<T>(action: () => Promise<T>): Promise<T> {
    return mutate(action);
  }
  /** Linked Tracon items, refreshed on load; their status shows on the board. */
  async function refreshTracon() {
    try { await api.traconRefresh(); } catch { /* the board carries the outcome */ }
    await loadBoard();
  }
  /** The last change counter seen; a move means a linked item changed. */
  let traconVersion: number | null = null;
  async function pollTracon() {
    if (!board?.tracon.available || document.visibilityState !== 'visible') return;
    try {
      const changes = await api.traconChanges();
      if (traconVersion !== null && changes.version !== traconVersion) await loadBoard();
      traconVersion = changes.version;
    } catch { /* the next poll tries again */ }
  }
  function traconStatus(): string {
    const t = board?.tracon;
    if (!t) return '';
    if (t.following === 'live') return 'Live';
    if (t.following === 'retrying') return 'Reconnecting to Tracon…';
    if (t.following === 'unsupported') return t.last_success_at ? `Refreshed ${new Date(t.last_success_at).toLocaleString()}; this node has no live updates` : 'This node has no live updates; refreshed on load';
    return t.last_success_at ? `Updated ${new Date(t.last_success_at).toLocaleString()}` : 'Not refreshed yet';
  }
  async function refreshJira() {
    refreshBusy = true;
    try { await api.refresh(); }
    catch (error) {
      // A missing Jira site is configuration, not a failed sync, so the board carries no record of it.
      if (error instanceof ApiError && error.code === 'jira_site_missing') mutationError = error.message;
      /* otherwise the board carries stable error metadata and recovery guidance */
    }
    finally { refreshBusy = false; await loadBoard(); }
  }
  function shownTasks(): Task[] {
    if (!board) return [];
    return filtered(laneTasks(board.tasks, view as State));
  }
  function morningToday() { return board ? filtered(todayTasks(board.tasks)) : []; }
  function morningDue() { return board ? filtered(reviewDueTasks(board.tasks, board.local_date)) : []; }
  function inboxVisible() { return board ? filtered(inboxTasks(board.tasks)) : []; }
  function tagOptions() { return board ? knownTags(board.tasks) : []; }
  function relativeDay(date: string) { return new Date(`${date}T12:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }); }
  function dayLabel(date: string) { return new Date(`${date}T12:00:00`).toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' }); }

  onMount(() => {
    readHash();
    // A read copy refreshes nothing: the node that owns the data does, and sends it.
    void loadBoard(true).then(() => { if (board?.tracon.available && !board.read_only) void refreshTracon(); });
    window.addEventListener('hashchange', readHash);
    const refreshOnFocus = () => { if (document.visibilityState === 'visible') void loadBoard(); };
    window.addEventListener('focus', refreshOnFocus);
    document.addEventListener('visibilitychange', refreshOnFocus);
    const timer = window.setInterval(() => { if (document.visibilityState === 'visible') void loadBoard(); }, 60_000);
    // Linked Tracon items change under the board: a cheap counter says when to reload.
    const traconTimer = window.setInterval(() => void pollTracon(), 3_000);
    return () => {
      window.clearInterval(traconTimer);
      window.removeEventListener('hashchange', readHash);
      window.removeEventListener('focus', refreshOnFocus);
      document.removeEventListener('visibilitychange', refreshOnFocus);
      window.clearInterval(timer);
    };
  });
</script>

<svelte:head><title>{lanes.find(item => item.id === view)?.label} · Workboard</title></svelte:head>
{#snippet rows(tasks: Task[], showProject = true)}
  <div class="task-list">{#each tasks as task (task.id)}<TaskRow {task} today={board?.local_date ?? ''} projectName={showProject ? projectName(task) : null} onTag={addTagFilter} readOnly={board?.read_only ?? false} onEdit={() => editorTask = task} />{/each}</div>
{/snippet}
<div class="app-shell" class:framed>
  <!-- Standalone (workboard serve), the sidebar holds the views and the sync status.
       Framed by Tracon, its rail is the only one: the views are a section nav and
       the status moves into the page head. -->
  {#if !framed}<aside class="sidebar">
    <nav aria-label="Workboard views">
      {#each lanes as lane (lane.id)}
        <a href={`#/${lane.id}`} class:active={view === lane.id} aria-current={view === lane.id ? 'page' : undefined}>
          <span>{lane.label}</span>{#if lane.id !== 'morning'}<span class="nav-count" class:waiting={lane.id === 'inbox' && counts().inbox > 0}>{counts()[lane.id]}</span>{/if}
        </a>
      {/each}
    </nav>
    <div class="sidebar-bottom"><span class="sync-dot" class:syncing={board?.sync.refresh_in_progress || refreshBusy}></span><div><strong>Jira snapshot</strong><small>{board?.sync.last_success_at ? `Updated ${new Date(board.sync.last_success_at).toLocaleString()}` : 'Never refreshed'}</small></div></div>
    {#if board?.tracon.available}<div class="sidebar-bottom tracon-status"><span class="sync-dot" class:live={board.tracon.following === 'live'} class:failed={Boolean(board.tracon.error_code) || board.tracon.following === 'retrying'}></span><div><strong>Tracon items</strong><small title={board.tracon.follow_error ?? undefined}>{board.tracon.error_code ? 'Last refresh failed' : traconStatus()}</small></div></div>{/if}
  </aside>{/if}

  <main class="main-content">
    <div class="content-wrap">
      <header class="phead">
        <h1 class="h4">{lanes.find(item => item.id === view)?.label}
          <b>{#if board?.local_date}<span>{dayLabel(board.local_date)}</span>{/if}{#if framed}<span class="status"><span class="sync-dot" class:syncing={board?.sync.refresh_in_progress || refreshBusy}></span>Jira {board?.sync.last_success_at ? `${age(board.sync.last_success_at)} ago` : 'never refreshed'}</span>{#if board?.tracon.available}<span class="status" title={board.tracon.follow_error ?? undefined}><span class="sync-dot" class:live={board.tracon.following === 'live'} class:failed={Boolean(board.tracon.error_code) || board.tracon.following === 'retrying'}></span>Tracon items {board.tracon.error_code ? 'last refresh failed' : traconStatus().toLowerCase()}</span>{/if}{/if}</b>
        </h1>
        <span class="grow"></span>
        <button class="btn" onclick={refreshJira} disabled={refreshBusy || board?.sync.refresh_in_progress || board?.read_only} title={board?.read_only ? 'The node that owns this board refreshes Jira' : undefined}>{refreshBusy || board?.sync.refresh_in_progress ? 'Refreshing…' : 'Refresh Jira'}</button>
        {#if !board?.read_only}<button class="btn p" onclick={() => showAdd = !showAdd}>Add task</button>{/if}
      </header>
      <!-- Framed always, and standalone once the sidebar is gone on a phone. -->
      <div class="views-nav" class:always={framed}>
        <SectionNav label="Workboard views" sections={lanes.map(lane => ({ value: lane.id, label: lane.label, count: lane.id === 'morning' ? undefined : counts()[lane.id], wait: lane.id === 'inbox' && counts().inbox > 0 }))} value={view} onchange={(next) => (location.hash = `#/${next}`)} />
      </div>
      {#if board?.read_only}<Banner tone="info" role="status">This is a read copy: another Tracon node on this channel owns this board's data and sent it. Make changes on that node; they are refused here.</Banner>{/if}
      {#if loadError}<Banner tone="crit" role="alert" detail={loadError}>Could not load the board{#snippet action()}<button class="lnk" onclick={() => loadBoard(true)}>Try again</button>{/snippet}</Banner>{/if}
      {#if board?.sync.error_code}<Banner tone="crit" role="status">{refreshErrorText(board.sync.error_code)}</Banner>{/if}
      {#if board?.tracon.available && board.tracon.error_code}<Banner tone="crit" role="status" detail={board.tracon.error_message ?? undefined}>Could not refresh the linked Tracon items. The board shows what it saw last.{#snippet action()}<button class="lnk" onclick={refreshTracon}>Try again</button>{/snippet}</Banner>{/if}
      {#if mutationError}<Banner tone="crit" role="alert">{mutationError}{#snippet action()}<button class="lnk" onclick={() => loadBoard()}>Reload board</button>{/snippet}</Banner>{/if}

      {#if showAdd && !board?.read_only}
        <form class="card add-panel" onsubmit={saveNew}>
          <div class="panel-title"><h2>New task</h2><button class="lnk" type="button" aria-label="Close new task form" onclick={() => showAdd = false}>Close</button></div>
          <label class="field"><span>Title</span><input class="input" bind:value={addTitle} maxlength="500" required placeholder="What needs doing?" /></label>
          <div class="form-grid"><label class="field"><span>Next action</span><input class="input" bind:value={addAction} maxlength="16384" placeholder="First concrete step (optional)" /></label><label class="field"><span>HTTPS or HTTP link</span><input class="input" bind:value={addLinkUrl} type="url" maxlength="2048" placeholder="https://…" /></label></div>
          {#if addLinkUrl}<label class="field"><span>Link label</span><input class="input" bind:value={addLinkLabel} maxlength="200" placeholder="Optional display label" /></label>{/if}
          <div class="form-grid"><label class="field"><span>Project</span><select class="select" bind:value={addProject}><option value="">No project</option>{#each projects() as project (project.id)}<option value={project.id}>{project.name}</option>{/each}</select></label><label class="field"><span>Tags</span><input class="input" bind:value={addTags} maxlength="1400" placeholder="person:sam, kind:ops" /></label></div>
          <label class="field"><span>Notes</span><textarea class="input" bind:value={addNotes} maxlength="16384" rows="3"></textarea></label>
          {#if addError}<Banner tone="crit" role="alert">{addError}</Banner>{/if}
          <div class="editor-actions"><button class="lnk" type="button" onclick={() => showAdd = false}>Cancel</button><button class="btn p" type="submit" disabled={adding}>{adding ? 'Adding…' : 'Add to Inbox'}</button></div>
        </form>
      {/if}

      {#if loading && !board}<Empty loading>Loading your board…</Empty>
      {:else if view === 'morning'}
        <FilterBar bind:filter projects={projects()} tags={tagOptions()} tracon={board?.tracon.available ?? false} label="Search morning tasks" />
        <section class="morning-section">
          <SectionHeader variant="pill" detail={morningToday().length}>today{#snippet aside()}<a class="lnk" href="#/next">Manage Next</a>{/snippet}</SectionHeader>
          {#if morningToday().length}{@render rows(morningToday())}
          {:else}<Empty>No focus items yet. Choose tasks from Next to put them in Today.{#snippet action()}<a class="lnk" href="#/next">Explore Next</a>{/snippet}</Empty>{/if}
        </section>
        <section class="morning-section">
          <SectionHeader variant="pill" detail={morningDue().length} hint="waiting and later commitments">review due</SectionHeader>
          {#if morningDue().length}{@render rows(morningDue())}
          {:else}<Empty>Nothing needs review today.</Empty>{/if}
        </section>
        <section class="morning-section">
          <SectionHeader variant="pill" detail={counts().inbox} hint="untriaged, kept out of your focus list">inbox{#snippet aside()}<a class="lnk" href="#/inbox">Review inbox</a>{/snippet}</SectionHeader>
        </section>
      {:else}
        {#if view === 'projects'}
          <ProjectsPanel
            readOnly={board?.read_only ?? false}
            projects={projects()}
            counts={openCountsByProject(board?.tasks ?? [])}
            onCreate={(input: ProjectInput) => projectAction(() => api.createProject(input))}
            tracon={board?.tracon.available ?? false}
            onUpdate={(project: Project, input: ProjectInput) => projectAction(() => api.updateProject(project.id, project.version, input))}
            onSetRepo={(project: Project, repo: string | null) => projectAction(() => api.setProjectRepo(project.id, project.version, repo))}
            onMove={(ids: string[]) => projectAction(() => api.orderProjects(ids))}
            onDelete={(project: Project) => projectAction(() => api.deleteProject(project.id, project.version))} />
        {:else}
          <FilterBar bind:filter projects={projects()} tags={tagOptions()} tracon={board?.tracon.available ?? false} label="Search tasks" />
          {#if view === 'inbox'}
            {@const tasks = inboxVisible()}
            {#if tasks.length && board?.read_only}{@render rows(tasks)}
            {:else if tasks.length}<div class="toolbar bulk-toolbar"><label class="check-label"><input class="ck" type="checkbox" checked={selectedVisible(tasks).length === tasks.length && tasks.length > 0} onchange={() => toggleAll(tasks)} /> Select all visible</label><span class="note">{selectedVisible(tasks).length} selected</span>{#if selectedVisible(tasks).length}<label class="pick"><span>project</span><select class="select" bind:value={assignTarget} aria-label="Project"><option value="">No project</option>{#each projects() as project (project.id)}<option value={project.id}>{project.name}</option>{/each}</select></label><button class="btn" onclick={bulkAssign}>Assign project</button><label class="pick"><span>review</span><input class="input mono" type="date" bind:value={reviewDate} aria-label="Review date" /></label><button class="btn" onclick={() => bulk('next')}>Move to Next</button><button class="btn" onclick={() => bulk('later')}>Move to Later</button><button class="lnk" onclick={() => bulk('done')}>Dismiss to Done</button>{/if}</div>
              <div class="task-list">{#each tasks as task (task.id)}<TaskRow {task} today={board?.local_date ?? ''} projectName={projectName(task)} onTag={addTagFilter} selectable selected={selected.includes(task.id)} onSelect={() => toggleSelected(task.id)} onEdit={() => editorTask = task} />{/each}</div>
            {:else}<Empty>{filterActive() ? 'No matching tasks. Try changing your search, project, or tag filter.' : 'Inbox is clear. New Jira issues and personal tasks will arrive here.'}{#snippet action()}{#if !filterActive() && !board?.read_only}<button class="lnk" onclick={() => showAdd = true}>Add a task</button>{/if}{/snippet}</Empty>{/if}
          {:else}
            {@const tasks = shownTasks()}
            {#if tasks.length && grouped.includes(view)}
              {#each groupByProject(tasks, projects()) as group (group.project?.id ?? 'none')}
                <section class="project-group">
                  <SectionHeader variant="pill" detail={group.tasks.length} hint={`${group.project ? `priority ${rank(group.project)}` : 'unsorted'}${group.project?.target_on ? ` · target ${relativeDay(group.project.target_on)}` : ''}`}>{group.project?.name ?? 'No project'}</SectionHeader>
                  {@render rows(group.tasks, false)}
                </section>
              {/each}
            {:else if tasks.length}{@render rows(tasks)}
            {:else}<Empty>{filterActive() ? 'No matching tasks. Try changing your search, project, or tag filter.' : `Nothing in ${lanes.find(item => item.id === view)?.label}. Tasks you move here will stay until you choose another state.`}{#snippet action()}{#if view === 'next' && !filterActive() && !board?.read_only}<button class="lnk" onclick={() => showAdd = true}>Add a task</button>{/if}{/snippet}</Empty>{/if}
          {/if}
        {/if}
      {/if}
    </div>
  </main>
</div>

{#if editorTask}<div class="dialog-backdrop"><div role="dialog" aria-modal="true" aria-labelledby="editor-title"><TaskEditor task={editorTask} readOnly={board?.read_only ?? false} projects={projects()} tracon={board?.tracon.available ?? false} onTracon={() => loadBoard()} onSave={saveEdit} onCancel={() => editorTask = null} onReload={() => reloadConflict(editorTask!.id)} /></div></div>{/if}
