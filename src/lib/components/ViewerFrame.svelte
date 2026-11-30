<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    kind,
    label,
    minHeight,
    rows = "minmax(0, 1fr) auto",
    expanded = $bindable(false),
    onkey,
    bar,
    children,
  }: {
    /** The viewer's own class on the frame, for its layout of the rows. */
    kind: string;
    /** Names the viewer for assistive tech when it takes keys. */
    label?: string;
    /** In px. */
    minHeight: number;
    /** The grid rows under the toolbar. */
    rows?: string;
    /** Filling the window; Esc or Close ends it. */
    expanded?: boolean;
    /** The viewer's own keys; the frame takes focus for them. */
    onkey?: (event: KeyboardEvent) => void;
    /** The toolbar's left part; Expand / Close sits at its right. */
    bar?: Snippet;
    children: Snippet;
  } = $props();

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape" && expanded) {
      expanded = false;
      return;
    }
    onkey?.(event);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_tabindex -->
<div
  class="viewer {kind}"
  class:expanded
  style:min-height="{minHeight}px"
  style:grid-template-rows="auto {rows}"
  role={onkey ? "application" : undefined}
  aria-label={onkey ? label : undefined}
  tabindex={onkey ? 0 : undefined}
  onkeydown={keydown}
>
  <div class="bar">
    {@render bar?.()}
    <button type="button" class="tbtn solo expand" onclick={() => (expanded = !expanded)} aria-pressed={expanded}
      >{expanded ? "Close" : "Expand"}</button
    >
  </div>
  {@render children()}
</div>

<style>
  .viewer {
    display: grid;
    height: 100%;
    outline: none;
    background: var(--panel);
  }
  .viewer.expanded {
    position: fixed;
    inset: 0;
    z-index: 50;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
  }
  .expand {
    margin-left: auto;
  }

  /* The toolbar buttons every viewer uses; a viewer's own rules for them still win. */
  :where(.viewer) :global(.seg) {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 5px;
    overflow: hidden;
  }
  :where(.viewer) :global(.tbtn) {
    all: unset;
    font-size: 10.5px;
    padding: 1px 7px;
    color: var(--muted);
    border-right: 1px solid var(--line);
    cursor: default;
    white-space: nowrap;
  }
  :where(.viewer) :global(.tbtn:last-child) {
    border-right: 0;
  }
  :where(.viewer) :global(.tbtn.solo) {
    border: 1px solid var(--line);
    border-radius: 5px;
  }
  :where(.viewer) :global(.tbtn:hover:not(:disabled)) {
    background: var(--hover);
    color: var(--fg);
  }
  :where(.viewer) :global(.tbtn.on) {
    background: var(--sel);
    color: var(--fg);
    font-weight: 600;
  }
  :where(.viewer) :global(.tbtn:disabled) {
    opacity: 0.4;
  }
  :where(.viewer) :global(.tbtn:focus-visible) {
    outline: 2px solid var(--l0);
  }
</style>
