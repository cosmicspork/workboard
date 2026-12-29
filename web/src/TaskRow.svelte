<script lang="ts">
  // A task as Tracon's queue row (@tracon/ui's .qrow): how long it has been
  // on the board | its state's icon (or the selection box in the Inbox) | the
  // title, then its facts and links | Edit. State is the 3px bar and its wash:
  // amber only for a review that is due, quiet for work set aside (rowTone).
  import { ICON } from '@tracon/ui/icons';
  import type { Task } from './lib/api';
  import { age, isReviewDue, rowTone } from './lib/views';
  let { task, onEdit, selectable = false, selected = false, onSelect = () => {}, projectName = null, onTag = () => {}, today = '', stateChip = 'none' }: {
    task: Task;
    onEdit: () => void;
    selectable?: boolean;
    selected?: boolean;
    onSelect?: () => void;
    projectName?: string | null;
    onTag?: (tag: string) => void;
    /** Today's date, YYYY-MM-DD: a review on or before it is due. */
    today?: string;
    stateChip?: 'state' | 'today' | 'none';
  } = $props();
  function relativeDay(date: string) {
    return new Date(`${date}T12:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  }
  const reviewDue = $derived(Boolean(today && isReviewDue(task, today)));
  const tone = $derived(rowTone(task, today));
  const icons: Record<Task['state'], string> = { inbox: ICON.ring_or_spinner, next: ICON.plan_update, waiting: ICON.closed, later: ICON.duration, done: ICON.check_mark };
  const isToday = $derived(task.state === 'next' && task.today);
  const stateLabel = $derived(isToday ? 'today' : task.state);
</script>

<div class="qrow gutter task-row tone-{tone}" class:today={task.state === 'next' && task.today} class:done={task.state === 'done'}>
  <span class="age" title={`On the board since ${new Date(task.created_at).toLocaleString()}`}>{age(task.created_at)}</span>
  {#if selectable}
    <span class="gi pickbox"><input class="ck" type="checkbox" aria-label={`Select ${task.title}`} checked={selected} onchange={onSelect} /></span>
  {:else}
    <span class="gi" aria-hidden="true">{icons[task.state]}</span>
  {/if}
  <div class="task-main">
    <div class="ti"><button class="task-title" onclick={onEdit}>{task.title}</button></div>
    <div class="qrow-meta">
      {#if stateChip === 'state' || (stateChip === 'today' && isToday)}<span class="chip solid state-tag">{stateLabel}</span>{/if}
      {#if projectName}<span class="project-tag">{projectName}</span>{/if}
      {#if task.next_action}<span class="next-action">next: {task.next_action}</span>{/if}
      {#if task.review_on}<span class="review-tag" class:due={reviewDue}>Review {relativeDay(task.review_on)}</span>{/if}
      {#if task.state === 'waiting' && task.waiting_for}<span>Waiting for {task.waiting_for}</span>{/if}
    </div>
    {#if task.tags.length || task.links.length}
      <div class="task-tags">{#each task.tags as tag (tag)}<button type="button" class="tag-chip" onclick={() => onTag(tag)}>{tag}</button>{/each}{#each task.links as link}<a class="lnk" href={link.url} target="_blank" rel="noopener noreferrer" title={link.url}>{link.name}</a>{/each}</div>
    {/if}
  </div>
  <span class="side"><button class="lnk" onclick={onEdit} aria-label={`Edit ${task.title}`}>Edit</button></span>
</div>
