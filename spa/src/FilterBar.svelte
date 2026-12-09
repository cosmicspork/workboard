<script lang="ts">
  import type { Project } from './lib/api';
  import { UNASSIGNED, type Filter } from './lib/views';
  let { filter = $bindable(), projects, tags, label, tracon = false }: { filter: Filter; projects: Project[]; tags: string[]; label: string; tracon?: boolean } = $props();
  let draft = $state('');

  function addTag(raw: string) {
    const tag = raw.trim().toLocaleLowerCase();
    draft = '';
    if (tag && !filter.tags.includes(tag)) filter.tags = [...filter.tags, tag];
  }
  function removeTag(tag: string) { filter.tags = filter.tags.filter(item => item !== tag); }
  function keydown(event: KeyboardEvent) {
    if (event.key === 'Enter' || event.key === ',') { event.preventDefault(); addTag(draft); }
    if (event.key === 'Backspace' && !draft && filter.tags.length) removeTag(filter.tags[filter.tags.length - 1]);
  }
  function picked(event: Event) {
    const value = (event.currentTarget as HTMLInputElement).value;
    if (tags.includes(value.trim().toLocaleLowerCase())) addTag(value);
  }
</script>

<!-- One line of filters, Tracon's .toolbar: the search, the two picks and the tag box. -->
<div class="toolbar list-toolbar">
  <input class="input grow" type="search" bind:value={filter.query} placeholder="Search title, notes, Jira key, tags" aria-label={label} />
  <label class="pick"><span>project</span><select class="select" bind:value={filter.projectId} aria-label="Project"><option value="">All work</option>{#each projects as project (project.id)}<option value={project.id}>{project.name}</option>{/each}<option value={UNASSIGNED}>No project</option></select></label>
  {#if tracon || filter.tracon}<label class="pick"><span>tracon</span><select class="select" bind:value={filter.tracon} aria-label="Tracon"><option value="">Any</option><option value="linked">In Tracon</option><option value="merged_open">Merged, not done</option></select></label>{/if}
  <input class="input mono tag-input" bind:value={draft} onkeydown={keydown} oninput={picked} list="known-tags" placeholder={filter.tags.length ? 'Add another tag' : 'tag, e.g. person:sam'} aria-label="Filter by tag" />
  <datalist id="known-tags">{#each tags as tag (tag)}<option value={tag}></option>{/each}</datalist>
</div>
{#if filter.tags.length}
  <div class="tag-filter">
    {#each filter.tags as tag (tag)}<span class="tag-chip active-chip">{tag}<button type="button" aria-label={`Remove tag filter ${tag}`} onclick={() => removeTag(tag)}>×</button></span>{/each}
    <button type="button" class="lnk" onclick={() => filter.tags = []}>Clear tags</button>
  </div>
{/if}
