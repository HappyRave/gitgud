<script lang="ts">
  import type { Snippet } from "svelte";
  import { registerModal, useFocusTrap } from "$lib/modal.svelte";

  let {
    open = true,
    suspended = false,
    label,
    labelledBy,
    layer,
    closeOnEscape = true,
    overlayClass = "",
    cardClass = "",
    cardStyle,
    cardEl = $bindable<HTMLElement | null>(null),
    onclose,
    onkeydown,
    children,
  }: {
    open?: boolean;
    suspended?: boolean;
    label?: string;
    labelledBy?: string;
    layer?: number;
    closeOnEscape?: boolean;
    overlayClass?: string;
    cardClass?: string;
    cardStyle?: string;
    cardEl?: HTMLElement | null;
    onclose: () => void;
    onkeydown?: (event: KeyboardEvent) => void;
    children: Snippet;
  } = $props();

  const active = () => open && !suspended;
  const visible = () => active() && !cardEl?.closest("[hidden], .off");
  const modal = registerModal(active);
  useFocusTrap(() => cardEl, () => visible() && modal.isTop);

  function handleCardKeydown(event: KeyboardEvent) {
    if (modal.isTop && visible()) {
      onkeydown?.(event);
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (!event.defaultPrevented && closeOnEscape && event.key === "Escape" && modal.isTop && visible()) {
      event.preventDefault();
      event.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div
  class="overlay {overlayClass}"
  class:shut={!open}
  style:z-index={layer}
  role="presentation"
  onclick={(e) => e.target === e.currentTarget && active() && modal.isTop && onclose()}
>
  <div
    bind:this={cardEl}
    class="modal-card {cardClass}"
    style={cardStyle}
    role="dialog"
    aria-modal="true"
    aria-label={labelledBy ? undefined : label}
    aria-labelledby={labelledBy}
    tabindex="-1"
    onkeydown={handleCardKeydown}
  >
    {@render children()}
  </div>
</div>
