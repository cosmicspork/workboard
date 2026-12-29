<script lang="ts">
  import type { Project, ProjectFields } from './lib/api';
  import { Banner, Empty, Row, SectionHeader, SideButton } from '@tracon/ui/svelte';
  let { projects, deleted, counts, onCreate, onUpdate, onMove, onDelete, onRestore }: {
    projects: Project[];
    /** Deleted ones, latest first, which can be brought back. */
    deleted: Project[];
    counts: Record<string, number>;
    onCreate: (input: ProjectFields) => Promise<unknown>;
    onUpdate: (project: Project, input: ProjectFields) => Promise<Project>;
    onMove: (ids: string[]) => Promise<unknown>;
    onDelete: (project: Project) => Promise<unknown>;
    onRestore: (project: Project) => Promise<unknown>;
  } = $props();

  let editing = $state<string | null>(null);
  let confirming = $state<string | null>(null);
  let name = $state('');
  let targetOn = $state('');
  let repo = $state('');
  let newName = $state('');
  let newTarget = $state('');
  let error = $state('');
  let busy = $state(false);

  function startEdit(project: Project) {
    editing = project.id;
    confirming = null;
    name = project.name;
    targetOn = project.target_on ?? '';
    repo = project.repo_remote ?? '';
    error = '';
  }
  async function run(action: () => Promise<unknown>) {
    error = '';
    busy = true;
    try { await action(); return true; }
    catch (reason) { error = reason instanceof Error ? reason.message : 'Could not save the project.'; return false; }
    finally { busy = false; }
  }
  async function save(event: SubmitEvent, project: Project) {
    event.preventDefault();
    if (await run(() => onUpdate(project, { name, target_on: targetOn || null, repo_remote: repo.trim() || null }))) editing = null;
  }
  async function create(event: SubmitEvent) {
    event.preventDefault();
    if (await run(() => onCreate({ name: newName, target_on: newTarget || null, repo_remote: null }))) {
      newName = ''; newTarget = '';
    }
  }
  function move(index: number, offset: number) {
    const ids = projects.map(project => project.id);
    const [moved] = ids.splice(index, 1);
    ids.splice(index + offset, 0, moved);
    void run(() => onMove(ids));
  }
  function dateLabel(date: string) { return new Date(`${date}T12:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }); }
</script>

{#if error}<Banner tone="crit" role="alert">{error}</Banner>{/if}
{#if projects.length}
  <ol class="project-list">
    {#each projects as project, index (project.id)}
      <li class="project-row">
        <span class="project-rank">{index + 1}</span>
        {#if editing === project.id}
          <form class="card project-edit" onsubmit={(event) => save(event, project)}>
            <div class="form-grid"><label class="field"><span>Name</span><input class="input" bind:value={name} maxlength="200" required /></label><label class="field"><span>Target date</span><input class="input mono" type="date" bind:value={targetOn} /></label></div>
            <label class="field"><span>Repository</span><input class="input" bind:value={repo} maxlength="2048" placeholder="git@github.com:org/repo.git" /></label>
            <p class="field-hint">Where “Start in Tracon” does the work for this project's tasks.</p>
            <div class="editor-actions"><button type="button" class="lnk" onclick={() => editing = null}>Cancel</button><button type="submit" class="btn p" disabled={busy}>Save project</button></div>
          </form>
        {:else}
          <Row>
            <div class="project-main">
              <button class="task-title" onclick={() => startEdit(project)}>{project.name}</button>
              <div class="task-meta">
                <span>{counts[project.id] ?? 0} open</span>
                {#if project.target_on}<span>target {dateLabel(project.target_on)}</span>{/if}
                {#if project.repo_remote}<span class="mono repo">{project.repo_remote}</span>{/if}
              </div>
            </div>
            {#if confirming === project.id}
              <span class="confirm"><span class="note">Delete {project.name}? Its tasks stay, with no project. You can restore it.</span><button class="btn d" onclick={() => run(() => onDelete(project))}>Delete</button><button class="lnk" onclick={() => confirming = null}>Keep</button></span>
            {/if}
            {#snippet actions()}
              <SideButton label={`Move ${project.name} up`} disabled={index === 0 || busy} onclick={() => move(index, -1)}>↑</SideButton>
              <SideButton label={`Move ${project.name} down`} disabled={index === projects.length - 1 || busy} onclick={() => move(index, 1)}>↓</SideButton>
              <SideButton label={`Delete ${project.name}`} disabled={confirming === project.id} onclick={() => confirming = project.id}>×</SideButton>
            {/snippet}
          </Row>
        {/if}
      </li>
    {/each}
  </ol>
{:else}
  <Empty>No projects yet. Add your priorities in order; tasks group under them in Next, Waiting, and Later.</Empty>
{/if}
<form class="card add-panel project-add" onsubmit={create}>
  <div class="panel-title"><h2>Add project</h2></div>
  <div class="form-grid"><label class="field"><span>Name</span><input class="input" bind:value={newName} maxlength="200" required placeholder="What it delivers" /></label><label class="field"><span>Target date</span><input class="input mono" type="date" bind:value={newTarget} /></label></div>
  <div class="editor-actions"><button type="submit" class="btn" disabled={busy}>Add project</button></div>
</form>
{#if deleted.length}
  <section class="project-group">
    <SectionHeader variant="pill" detail={deleted.length}>deleted</SectionHeader>
    {#each deleted as project (project.id)}
      <div class="deleted-project"><span>{project.name}</span><button class="lnk" disabled={busy} aria-label={`Restore ${project.name}`} onclick={() => run(() => onRestore(project))}>Restore</button></div>
    {/each}
  </section>
{/if}
