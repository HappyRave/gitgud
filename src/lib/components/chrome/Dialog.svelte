<script lang="ts">
  import type { Snippet } from "svelte";
  import ModalShell from "./ModalShell.svelte";

  let {
    title,
    heading,
    width = 460,
    gap = 8,
    layer,
    hint,
    suspended = false,
    oncancel,
    onsubmit,
    children,
    actions,
    footer,
  }: {
    title: string;
    /** Rich heading in place of `title` (which still names the dialog). */
    heading?: Snippet;
    width?: number;
    /** Px between the body's pieces. */
    gap?: number;
    /** The overlay's `--z-*` layer, when it isn't `--z-modal`. */
    layer?: string;
    /** Muted note at the left of the standard footer. */
    hint?: string;
    suspended?: boolean;
    oncancel: () => void;
    /** Makes the dialog a form: Enter in a field submits, through a `type="submit"` action. */
    onsubmit?: () => void;
    children: Snippet;
    /** The confirm button(s) of the standard footer: hint, Cancel (Esc), then these. */
    actions?: Snippet;
    /** A whole custom footer, for dialogs that don't fit the standard one. */
    footer?: Snippet;
  } = $props();

  const headingId = `dlg-${Math.random().toString(36).slice(2, 8)}`;

  function submit(event: SubmitEvent) {
    event.preventDefault();
    onsubmit?.();
  }
</script>

<ModalShell {suspended} labelledBy={headingId} {layer} cardClass="dlg" cardStyle="--w: {width}px" onclose={oncancel}>
  <h2 id={headingId} class:rich={!!heading}>
    {#if heading}{@render heading()}{:else}{title}{/if}
  </h2>
  <svelte:element this={onsubmit ? "form" : "div"} class="inner" onsubmit={submit}>
    <div class="body" style:gap="{gap}px">{@render children()}</div>
    {#if actions}
      <div class="bt">
        {#if hint}<span class="ab">{hint}</span>{/if}
        <span class="sp"></span>
        <button type="button" onclick={oncancel}><span class="run">Cancel <span class="k">Esc</span></span></button>
        {@render actions()}
      </div>
    {:else if footer}
      <div class="bt">{@render footer()}</div>
    {/if}
  </svelte:element>
</ModalShell>

<style>
  :global(.modal-card.dlg) {
    width: min(var(--w, 460px), 92vw);
    /* The overlay keeps 12vh above. Taller than the rest, the body scrolls and the buttons stay in view. */
    max-height: calc(88vh - 16px);
    padding: 14px 16px 12px;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font: 600 15px var(--display);
  }
  h2.rich {
    font-weight: 500;
  }
  h2.rich :global(b) {
    font-weight: 700;
  }
  .inner {
    display: contents;
  }
  .body {
    display: grid;
    align-content: start;
    min-height: 0;
    overflow-y: auto;
  }
  .bt {
    display: flex;
    gap: 6px;
    align-items: center;
  }
</style>
