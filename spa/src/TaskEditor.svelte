<script lang="ts">
  import { api, ApiError, stageLabels, type Link, type Project, type State, type Task, type TraconLink, type UpdateTask } from './lib/api';
  import { parseTags } from './lib/views';
  import { Banner, Segmented, Toggle } from '@tracon/ui/svelte';

  const states: { value: State; label: string }[] = [
    { value: 'inbox', label: 'Inbox' }, { value: 'next', label: 'Next' }, { value: 'waiting', label: 'Waiting' },
    { value: 'later', label: 'Later' }, { value: 'done', label: 'Done' }
  ];

  export let task: Task;
  export let onSave: (input: UpdateTask) => Promise<void>;
  export let onCancel: () => void;
  export let onReload: () => Promise<Task | undefined>;
  export let projects: Project[] = [];
  /** Running under Tracon with the node's socket: the Tracon controls show. */
  export let tracon = false;
  /** After a Tracon change, so the board shows it. */
  export let onTracon: () => unknown = () => {};
  /** A read copy: every write is refused here, so the editor opens as a view. */
  export let readOnly = false;
  let titleOverride = task.title_override ?? (task.jira ? '' : task.title);
  let nextAction = task.next_action;
  let notes = task.notes;
  let state: State = task.state;
  let today = task.today;
  let waitingFor = task.waiting_for ?? '';
  let reviewOn = task.review_on ?? '';
  let links: Link[] = task.links.map(link => ({ ...link }));
  let projectId = task.project_id ?? '';
  let tags = task.tags.join(', ');
  let busy = false;
  let error = '';
  let conflict = false;
  let editVersion = task.version;
  let copied = false;
  let link: TraconLink | null = task.tracon;
  let repoProject = projects.find(project => project.id === task.effective_project_id);
  let repo = repoProject?.repo_remote ?? '';
  let saveRepo = false;
  let workId = '';
  let traconBusy = false;
  let traconError = '';
  let confirmUnlink = false;

  $: derivedProject = task.project_source === 'jira' ? projects.find(project => project.id === task.effective_project_id) : undefined;
  function addLink() { links = [...links, { label: '', url: '' }]; }
  function removeLink(index: number) { links = links.filter((_, itemIndex) => itemIndex !== index); }
  function changeState(value: string) {
    state = value as State;
    if (state !== 'next') today = false;
  }
  async function copyId() {
    try {
      await navigator.clipboard.writeText(task.id);
      copied = true;
      setTimeout(() => { copied = false; }, 1500);
    } catch { copied = false; }
  }
  async function traconAction(action: () => Promise<Task>) {
    traconError = '';
    traconBusy = true;
    try {
      link = (await action()).tracon;
      confirmUnlink = false;
      workId = '';
      await onTracon();
    } catch (reason) {
      traconError = reason instanceof Error ? reason.message : 'Tracon could not do that.';
    } finally { traconBusy = false; }
  }
  const startInTracon = () => traconAction(() => api.traconStart(task.id, repo.trim() || null, saveRepo));
  const linkExisting = () => traconAction(() => api.traconLink(task.id, workId.trim()));
  const unlink = () => traconAction(() => api.traconUnlink(task.id, link!.work_id));
  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (readOnly) return;
    error = '';
    conflict = false;
    busy = true;
    try {
      await onSave({
        version: editVersion,
        title_override: task.jira && !titleOverride.trim() ? null : titleOverride,
        next_action: nextAction,
        notes,
        state,
        today: state === 'next' && today,
        waiting_for: state === 'waiting' && waitingFor.trim() ? waitingFor : null,
        review_on: (state === 'waiting' || state === 'later') ? (reviewOn || null) : null,
        links: links.filter(link => link.url.trim()),
        project_id: projectId || null,
        tags: parseTags(tags)
      });
    } catch (reason) {
      conflict = reason instanceof ApiError && reason.code === 'task_conflict';
      error = reason instanceof Error ? reason.message : 'Could not save changes.';
    } finally { busy = false; }
  }
  async function reloadConflict() {
    const fresh = await onReload();
    if (!fresh) return;
    editVersion = fresh.version;
    titleOverride = fresh.title_override ?? (fresh.jira ? '' : fresh.title);
    nextAction = fresh.next_action;
    notes = fresh.notes;
    state = fresh.state;
    today = fresh.today;
    waitingFor = fresh.waiting_for ?? '';
    reviewOn = fresh.review_on ?? '';
    links = fresh.links.map(link => ({ ...link }));
    projectId = fresh.project_id ?? '';
    tags = fresh.tags.join(', ');
    error = '';
    conflict = false;
  }
</script>

<form class="card editor" onsubmit={submit} aria-labelledby="editor-title">
  <div class="editor-heading"><h2 id="editor-title">{readOnly ? 'Task' : 'Edit task'}</h2><button class="lnk" type="button" aria-label="Close editor" onclick={onCancel}>Close</button></div>
  <div class="task-id"><span>Workboard ID</span><code>{task.id}</code><button type="button" class="lnk" onclick={copyId}>{copied ? 'Copied' : 'Copy'}</button></div>
  {#if task.jira}<p class="source-note">Imported from <strong>{task.jira.key}</strong>. Leave personal title blank to use the Jira summary: “{task.jira.summary}”.</p>{/if}
  <label class="field"><span>Personal title</span><input class="input" bind:value={titleOverride} readonly={readOnly} maxlength="500" placeholder={task.jira ? task.jira.summary : 'Task title'} required={!task.jira} /></label>
  <label class="field"><span>Next action</span><textarea class="input" bind:value={nextAction} readonly={readOnly} maxlength="16384" rows="2" placeholder="The next concrete step"></textarea></label>
  <div class="form-grid">
    {#if readOnly}<label class="field"><span>State</span><input class="input" readonly value={states.find(item => item.value === state)?.label ?? state} /></label>
    {:else}<div class="field"><span>State</span><Segmented options={states} value={state} label="State" onchange={changeState} /></div>{/if}
    {#if state === 'next'}<Toggle checked={today} title="Select for Today" hint="Focus on it in Morning." disabled={readOnly} onchange={(value) => (today = value)} />{/if}
    {#if state === 'waiting'}<label class="field"><span>Waiting for</span><input class="input" bind:value={waitingFor} readonly={readOnly} maxlength="500" /></label>{/if}
    {#if state === 'waiting' || state === 'later'}<label class="field"><span>Review on</span><input class="input mono" type="date" bind:value={reviewOn} readonly={readOnly} /></label>{/if}
  </div>
  <div class="form-grid">
    <label class="field"><span>Project</span><select class="select" bind:value={projectId} disabled={readOnly}><option value="">{derivedProject ? `Automatic (from Jira: ${derivedProject.name})` : 'No project'}</option>{#each projects as project (project.id)}<option value={project.id}>{project.name}</option>{/each}</select></label>
    <label class="field"><span>Tags</span><input class="input" bind:value={tags} readonly={readOnly} maxlength="1400" placeholder="person:sam, kind:ops" /></label>
  </div>
  {#if task.jira_tags.length}<p class="field-hint">From Jira: {task.jira_tags.join(', ')}</p>{/if}
  <label class="field"><span>Notes</span><textarea class="input" bind:value={notes} readonly={readOnly} maxlength="16384" rows="5"></textarea></label>
  <fieldset><legend>Links</legend>
    {#each links as link, index (index)}
      <div class="link-edit"><label class="field"><span>Label</span><input class="input" bind:value={link.label} readonly={readOnly} maxlength="200" /></label><label class="field"><span>URL</span><input class="input" type="url" bind:value={link.url} readonly={readOnly} maxlength="2048" placeholder="https://…" /></label>{#if !readOnly}<button class="lnk d" type="button" aria-label="Remove link" onclick={() => removeLink(index)}>Remove</button>{/if}</div>
    {/each}
    {#if links.length < 20 && !readOnly}<button type="button" class="lnk" onclick={addLink}>Add link</button>{/if}
  </fieldset>
  {#if tracon}
    <section class="tracon-panel" aria-labelledby="tracon-heading">
      <h3 id="tracon-heading">Tracon</h3>
      {#if link}
        <div class="tracon-row"><span class="stage-badge {link.stage}">{stageLabels[link.stage]}</span><code>{link.work_id}</code>{#if link.title}<span>{link.title}</span>{/if}</div>
        <div class="tracon-row">{#if link.change_url}<a class="lnk" href={link.change_url} target="_blank" rel="noopener noreferrer">Open the change</a>{/if}{#if link.synced_at}<span class="note">Seen {new Date(link.synced_at).toLocaleString()}</span>{/if}</div>
        {#if readOnly}<!-- A read copy can't unlink. -->
        {:else if confirmUnlink}
          <div class="tracon-row"><span class="note">Unlink? The item stays in Tracon as it is.</span><button type="button" class="btn d" disabled={traconBusy} onclick={unlink}>Unlink</button><button type="button" class="lnk" onclick={() => (confirmUnlink = false)}>Keep</button></div>
        {:else}
          <div class="tracon-row"><button type="button" class="lnk" onclick={() => (confirmUnlink = true)}>Unlink</button></div>
        {/if}
      {:else if readOnly}
        <p class="note">Not linked to a Tracon item.</p>
      {:else}
        <label class="field"><span>Repository</span><input class="input" bind:value={repo} maxlength="2048" placeholder="git@github.com:org/repo.git" /></label>
        {#if repoProject && !repoProject.repo_remote && repo.trim()}<label class="check-label"><input class="ck" type="checkbox" bind:checked={saveRepo} /> Save as {repoProject.name}'s repository</label>{/if}
        <p class="field-hint">Creates one work item there{task.jira ? `, titled “${task.jira.key}: …”, with the Jira link and description` : ''} and this task's next action and notes. Tracon owns it from then on.</p>
        <div class="tracon-row"><button type="button" class="btn" disabled={traconBusy || !repo.trim()} onclick={startInTracon}>{traconBusy ? 'Starting…' : 'Start in Tracon'}</button></div>
        <div class="tracon-row"><label class="field"><span>Or link an existing item</span><input class="input" bind:value={workId} maxlength="64" placeholder="Work item id" /></label><button type="button" class="lnk" disabled={traconBusy || workId.trim().length < 6} onclick={linkExisting}>Link</button></div>
      {/if}
      {#if traconError}<Banner tone="crit" role="alert">{traconError}</Banner>{/if}
    </section>
  {/if}
  {#if error}<Banner tone="crit" role="alert">{error}{#snippet action()}{#if conflict}<button type="button" class="lnk" onclick={reloadConflict}>Reload latest task</button>{/if}{/snippet}</Banner>{/if}
  <div class="editor-actions"><button type="button" class="lnk" onclick={onCancel}>{readOnly ? 'Close' : 'Cancel'}</button>{#if !readOnly}<button type="submit" class="btn p" disabled={busy}>{busy ? 'Saving…' : 'Save changes'}</button>{/if}</div>
</form>
