<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    kind,
    label,
    minHeight,
    rows = "minmax(0, 1fr) auto",
    wrapBar = false,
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
    wrapBar?: boolean;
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
  <div class="bar" class:wrap={wrapBar}>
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
    z-index: var(--z-expanded);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
  }
  .bar.wrap {
    flex-wrap: wrap;
  }
  .expand {
    margin-left: auto;
  }
</style>
