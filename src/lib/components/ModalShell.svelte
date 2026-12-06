<script lang="ts">
  import type { Snippet } from "svelte";
  import { registerModal, useFocusTrap } from "$lib/modal.svelte";

  let {
    open = true,
    label,
    closeOnEscape = true,
    overlayClass = "",
    cardClass = "",
    cardEl = $bindable<HTMLElement | null>(null),
    onclose,
    onkeydown,
    children,
  }: {
    open?: boolean;
    label: string;
    closeOnEscape?: boolean;
    overlayClass?: string;
    cardClass?: string;
    cardEl?: HTMLElement | null;
    onclose: () => void;
    onkeydown?: (event: KeyboardEvent) => void;
    children: Snippet;
  } = $props();

  const modal = registerModal(() => open);
  useFocusTrap(
    () => cardEl,
    () => open && modal.isTop,
  );

  function handleKeydown(event: KeyboardEvent) {
    if (!modal.isTop) {
      return;
    }
    onkeydown?.(event);
    if (!event.defaultPrevented && closeOnEscape && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onclose();
    }
  }
</script>

<div class="overlay {overlayClass}" class:shut={!open} role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div
    bind:this={cardEl}
    class="modal-card {cardClass}"
    role="dialog"
    aria-modal="true"
    aria-label={label}
    tabindex="-1"
    onkeydown={handleKeydown}
  >
    {@render children()}
  </div>
</div>
