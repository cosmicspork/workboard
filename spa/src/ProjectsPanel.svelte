<script lang="ts">
  import type { Project, ProjectInput } from './lib/api';
  import { parseJiraKeys } from './lib/views';
  import { Banner, Empty, Row, SideButton } from '@tracon/ui/svelte';
  let { projects, counts, tracon = false, readOnly = false, onCreate, onUpdate, onSetRepo, onMove, onDelete }: {
    projects: Project[];
    counts: Record<string, number>;
    /** Running under Tracon: a project can name its repository. */
    tracon?: boolean;
    /** A read copy: every write is refused here, so the list is only shown. */
    readOnly?: boolean;
    onCreate: (input: ProjectInput) => Promise<unknown>;
    onUpdate: (project: Project, input: ProjectInput) => Promise<Project>;
    onSetRepo: (project: Project, repo: string | null) => Promise<Project>;
    onMove: (ids: string[]) => Promise<unknown>;
    onDelete: (project: Project) => Promise<unknown>;
  } = $props();

  let editing = $state<string | null>(null);
  let confirming = $state<string | null>(null);
  let name = $state('');
  let targetOn = $state('');
  let keys = $state('');
  let repo = $state('');
  let newName = $state('');
  let newTarget = $state('');
  let newKeys = $state('');
  let error = $state('');
  let busy = $state(false);

  function startEdit(project: Project) {
    editing = project.id;
    confirming = null;
    name = project.name;
    targetOn = project.target_on ?? '';
    keys = project.jira_keys.join(', ');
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
    const wanted = repo.trim() || null;
    if (await run(async () => {
      const saved = await onUpdate(project, { name, target_on: targetOn || null, jira_keys: parseJiraKeys(keys) });
      if (tracon && wanted !== (project.repo_remote ?? null)) await onSetRepo(saved, wanted);
    })) editing = null;
  }
  async function create(event: SubmitEvent) {
    event.preventDefault();
    if (await run(() => onCreate({ name: newName, target_on: newTarget || null, jira_keys: parseJiraKeys(newKeys) }))) {
      newName = ''; newTarget = ''; newKeys = '';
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
            <label class="field"><span>Jira keys</span><input class="input" bind:value={keys} placeholder="APP-264, WEB-22, or a project key like APP" /></label>
            <p class="field-hint">An issue or epic key matches that issue and its children; a project key catches any remaining issue in that Jira project.</p>
            {#if tracon}<label class="field"><span>Repository</span><input class="input" bind:value={repo} maxlength="2048" placeholder="git@github.com:org/repo.git" /></label>
            <p class="field-hint">Where “Start in Tracon” creates work items for this project's tasks.</p>{/if}
            <div class="editor-actions"><button type="button" class="lnk" onclick={() => editing = null}>Cancel</button><button type="submit" class="btn p" disabled={busy}>Save project</button></div>
          </form>
        {:else}
          <Row>
            <div class="project-main">
              {#if readOnly}<span class="task-title">{project.name}</span>{:else}<button class="task-title" onclick={() => startEdit(project)}>{project.name}</button>{/if}
              <div class="task-meta">
                <span>{counts[project.id] ?? 0} open</span>
                {#if project.target_on}<span>target {dateLabel(project.target_on)}</span>{/if}
                {#each project.jira_keys as key (key)}<span class="tag">{key}</span>{/each}
                {#if tracon && project.repo_remote}<span class="mono repo">{project.repo_remote}</span>{/if}
              </div>
            </div>
            {#if confirming === project.id}
              <span class="confirm"><span class="note">Delete {project.name}? Its tasks keep their state and lose the project.</span><button class="btn d" onclick={() => run(() => onDelete(project))}>Delete</button><button class="lnk" onclick={() => confirming = null}>Keep</button></span>
            {/if}
            {#snippet actions()}{#if !readOnly}
              <SideButton label={`Move ${project.name} up`} disabled={index === 0 || busy} onclick={() => move(index, -1)}>↑</SideButton>
              <SideButton label={`Move ${project.name} down`} disabled={index === projects.length - 1 || busy} onclick={() => move(index, 1)}>↓</SideButton>
              <SideButton label={`Delete ${project.name}`} disabled={confirming === project.id} onclick={() => confirming = project.id}>×</SideButton>
            {/if}{/snippet}
          </Row>
        {/if}
      </li>
    {/each}
  </ol>
{:else}
  <Empty>{readOnly ? 'No projects yet.' : 'No projects yet. Add your priorities in order; tasks group under them in Next, Waiting, and Later.'}</Empty>
{/if}
{#if !readOnly}
<form class="card add-panel project-add" onsubmit={create}>
  <div class="panel-title"><h2>Add project</h2></div>
  <div class="form-grid"><label class="field"><span>Name</span><input class="input" bind:value={newName} maxlength="200" required placeholder="App4adm to Kubernetes" /></label><label class="field"><span>Target date</span><input class="input mono" type="date" bind:value={newTarget} /></label></div>
  <label class="field"><span>Jira keys</span><input class="input" bind:value={newKeys} placeholder="APP-264, WEB-22, or a project key like APP" /></label>
  <div class="editor-actions"><button type="submit" class="btn" disabled={busy}>Add project</button></div>
</form>
{/if}
