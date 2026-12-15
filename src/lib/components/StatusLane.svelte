<script lang="ts" module>
  import type { IconName } from "$lib/icons";

  export interface LaneAction {
    label: string;
    run: () => void;
    primary?: boolean;
    disabled?: boolean;
  }

  export interface LaneNotice {
    id: string;
    /** Its accessible name, when tests or screen readers need one. */
    label?: string;
    strong?: string;
    text: string;
    actions?: LaneAction[];
    /** A reminder, not a call: no tint, its action a link. */
    quiet?: boolean;
    /** A quiet notice's mark, a warning when not given. */
    icon?: IconName;
  }
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    notices,
    children,
  }: {
    /** Most urgent first: the first shows in the lane, the rest behind "+N". */
    notices: LaneNotice[];
    /** What the lane shows with no notice. */
    children?: Snippet;
  } = $props();

  let open = $state(false);
  let laneEl = $state<HTMLDivElement | null>(null);
  const top = $derived(notices[0] ?? null);
  const rest = $derived(notices.slice(1));
  const showList = $derived(open && rest.length > 0);
</script>

<svelte:window
  onpointerdown={(e) => {
    if (open && laneEl && e.target instanceof Node && !laneEl.contains(e.target)) {
      open = false;
    }
  }}
  onkeydown={(e) => {
    if (open && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      open = false;
    }
  }}
/>

{#snippet notice(n: LaneNotice)}
  <span class="n" role="status" aria-label={n.label}>
    {#if n.quiet}<span class="mark" class:plain={n.icon}><Icon name={n.icon ?? "warning"} /></span>{/if}
    <span class="t" title={n.quiet ? n.text : undefined}>
      {#if n.strong}<b>{n.strong}</b>{/if}
      {n.text}
    </span>
    {#each n.actions ?? [] as a (a.label)}
      <button type="button" class={n.quiet ? "link" : "xxs"} class:pri={a.primary} disabled={a.disabled} onclick={a.run}>{a.label}</button>
    {/each}
  </span>
{/snippet}

<div class="lane" class:note={!!top} class:quiet={top?.quiet} bind:this={laneEl}>
  {#if top}
    {@render notice(top)}
    {#if rest.length}
      <button
        type="button"
        class="more"
        aria-expanded={showList}
        aria-label="{rest.length} more {rest.length === 1 ? 'notice' : 'notices'}"
        onclick={() => (open = !open)}>+{rest.length}</button
      >
    {/if}
  {:else}
    {@render children?.()}
  {/if}
  {#if showList}
    <div class="list" role="group" aria-label="More notices">
      {#each rest as n (n.id)}
        <div class="row" class:quiet={n.quiet}>{@render notice(n)}</div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .lane {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    height: var(--lane-h);
    padding: 0 10px;
    border-top: 1px solid var(--line);
    color: var(--muted);
    font: 11px var(--mono);
    white-space: nowrap;
  }
  .lane.note,
  .row {
    background: var(--warn);
    color: var(--warn-ink);
    font: 11.5px var(--body);
  }
  .lane.quiet,
  .row.quiet {
    background: var(--bg);
    color: var(--fg);
  }
  .mark {
    flex: none;
    color: var(--warn-ink);
  }
  .mark.plain {
    color: var(--muted);
  }
  .n {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .t {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .t b {
    color: var(--fg);
    margin-right: 3px;
  }
  .xxs {
    flex: none;
  }
  .more {
    border: 0;
    height: auto;
    color: inherit;
    flex: none;
    padding: 0 6px;
    border-radius: 9px;
    font: 600 10px var(--mono);
    background: color-mix(in srgb, currentColor 16%, transparent);
    cursor: default;
  }
  .list {
    position: absolute;
    left: 6px;
    right: 6px;
    bottom: calc(100% + 4px);
    z-index: var(--z-local-pop);
    display: grid;
    gap: 1px;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow: hidden;
    background: var(--line);
    box-shadow: var(--shadow-pop);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--lane-h);
    padding: 3px 9px;
    white-space: normal;
  }
</style>
