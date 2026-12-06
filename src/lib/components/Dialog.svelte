<script lang="ts">
  import type { Snippet } from "svelte";
  import { registerModal, useFocusTrap } from "$lib/modal.svelte";

  let {
    title,
    heading,
    width = 460,
    layer = 20,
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
    /** z-index of the overlay; above Settings' 40 for a dialog that can open over it. */
    layer?: number;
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
  let dlgEl = $state<HTMLElement | null>(null);
  const visible = () => !suspended && !dlgEl?.closest("[hidden], .off");
  const modal = registerModal(() => !suspended);
  useFocusTrap(() => dlgEl, () => visible());

  function submit(event: SubmitEvent) {
    event.preventDefault();
    onsubmit?.();
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && modal.isTop && visible()) {
      event.preventDefault();
      oncancel();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="overlay" style:z-index={layer} role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" bind:this={dlgEl} style:--w="{width}px" role="dialog" aria-modal="true" aria-labelledby={headingId} tabindex="-1">
    <h2 id={headingId} class:rich={!!heading}>
      {#if heading}{@render heading()}{:else}{title}{/if}
    </h2>
    <svelte:element this={onsubmit ? "form" : "div"} class="inner" onsubmit={submit}>
      <div class="body">{@render children()}</div>
      {#if actions}
        <div class="bt">
          {#if hint}<span class="ab">{hint}</span>{/if}
          <span class="sp"></span>
          <button type="button" onclick={oncancel}>Cancel <span class="k">Esc</span></button>
          {@render actions()}
        </div>
      {:else if footer}
        <div class="bt">{@render footer()}</div>
      {/if}
    </svelte:element>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.35);
    display: grid;
    place-items: start center;
    padding-top: 12vh;
  }
  .dlg {
    width: min(var(--w, 460px), 92vw);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    box-shadow: 0 18px 60px rgba(0, 0, 0, 0.3);
    padding: 14px 16px 12px;
    display: grid;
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
    gap: 8px;
  }
  .bt {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .sp {
    flex: 1;
  }
</style>
