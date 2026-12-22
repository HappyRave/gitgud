<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { getViewerSlot, type Fact } from "$lib/viewers/slot.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    kind,
    label,
    rows = "minmax(0, 1fr) auto",
    expanded = $bindable(false),
    facts = [],
    onkey,
    bar,
    children,
  }: {
    /** The viewer's own class on the frame, for its layout of the rows. */
    kind: string;
    /** Names the viewer for assistive tech when it takes keys. */
    label?: string;
    /** The grid rows under the toolbar. */
    rows?: string;
    /** Filling the window; Esc or Close ends it. */
    expanded?: boolean;
    /** What to say beside the file's name; in the toolbar when nothing above shows the name. */
    facts?: Fact[];
    /** The viewer's own keys; the frame takes focus for them. */
    onkey?: (event: KeyboardEvent) => void;
    /** The viewer's controls. */
    bar?: Snippet;
    children: Snippet;
  } = $props();

  const slot = getViewerSlot();
  let frame = $state<HTMLDivElement>();
  /** Too little room for more than the content and its controls. */
  const SHORT = 260;
  let height = $state(0);

  function fill() {
    expanded = true;
    // Esc must land here, not on the button covered by now.
    frame?.focus();
  }

  onMount(() => {
    // Took over from another viewer that filled the window.
    if (expanded) {
      fill();
    }
  });

  $effect(() => {
    if (!slot) {
      return;
    }
    slot.fill = fill;
    return () => {
      if (slot.fill === fill) {
        slot.fill = null;
      }
    };
  });

  $effect(() => {
    if (!slot) {
      return;
    }
    const mine = facts;
    slot.facts = mine;
    return () => {
      if (slot.facts === mine) {
        slot.facts = [];
      }
    };
  });

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape" && expanded) {
      expanded = false;
      event.preventDefault();
    } else if (!event.ctrlKey && !event.altKey && !event.metaKey && !typesOrPresses(event)) {
      onkey?.(event);
    }
    // A key used here stays here: the panes behind listen on the window.
    if (event.defaultPrevented) {
      event.stopPropagation();
    }
  }

  /** The key belongs to the control that has focus: typing in a field, Space on a button. */
  function typesOrPresses({ target, key }: KeyboardEvent): boolean {
    return target instanceof Element && !!target.closest(key === " " ? "input, select, button" : "input, select");
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_tabindex -->
<div
  class="viewer {kind}"
  class:expanded
  class:short={height > 0 && height < SHORT}
  style:grid-template-rows="auto {rows}"
  role={onkey ? "application" : undefined}
  aria-label={onkey ? label : undefined}
  tabindex={onkey ? 0 : -1}
  bind:this={frame}
  bind:clientHeight={height}
  onkeydown={keydown}
>
  <div class="bar">
    {@render bar?.()}
    {#if (!slot || expanded) && facts.length}
      <span class="facts">{facts.map((f) => f.text).join(" · ")}</span>
    {/if}
    {#if expanded}
      <button type="button" class="sm end" onclick={() => (expanded = false)}><span class="run">Close <span class="k">Esc</span></span></button>
    {:else if !slot}
      <button type="button" class="ghost icon sm end" title="Fill the window (Esc goes back)" aria-label="Fill the window" onclick={fill}><Icon name="expand" /></button>
    {/if}
  </div>
  {@render children()}
</div>

<style>
  .viewer {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    height: 100%;
    background: var(--panel);
  }
  .viewer:focus {
    outline: none;
  }
  .viewer:focus-visible {
    outline: 2px solid var(--l0);
    outline-offset: -2px;
  }
  .viewer.expanded {
    position: fixed;
    inset: 0;
    z-index: var(--z-expanded);
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    min-height: 29px;
    padding: 3px 10px;
    border-bottom: 1px solid var(--line);
    color: var(--muted);
    font: 11.5px var(--body);
  }
  .bar:not(:has(> *)) {
    min-height: 0;
    padding: 0;
    border: 0;
  }
  .facts {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .end {
    margin-left: auto;
  }
</style>
