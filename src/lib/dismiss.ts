import type { Attachment } from "svelte/attachments";

export interface DismissOptions {
  active?: () => boolean;
  inside?: () => (Node | null | undefined)[];
  escape?: boolean;
  preventEscape?: boolean;
  stopEscape?: boolean;
}

/**
 * Dismisses a floating popover on an outside `pointerdown` (outside `node` and any
 * extra `inside` elements) or on `Escape`.
 */
export function dismissOnOutside(onDismiss: () => void, options: DismissOptions = {}): Attachment<HTMLElement> {
  return (node) => {
    const isActive = () => options.active?.() ?? true;

    function onPointerDown(event: PointerEvent) {
      if (!isActive() || !(event.target instanceof Node)) {
        return;
      }
      if (node.contains(event.target)) {
        return;
      }
      if (options.inside?.().some((extra) => extra?.contains(event.target as Node))) {
        return;
      }
      onDismiss();
    }

    function onKeydown(event: KeyboardEvent) {
      if (!isActive() || event.defaultPrevented || event.key !== "Escape") {
        return;
      }
      if (options.preventEscape) {
        event.preventDefault();
      }
      if (options.stopEscape) {
        event.stopPropagation();
      }
      onDismiss();
    }

    window.addEventListener("pointerdown", onPointerDown);
    const listenEscape = options.escape ?? true;
    if (listenEscape) {
      window.addEventListener("keydown", onKeydown);
    }
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      if (listenEscape) {
        window.removeEventListener("keydown", onKeydown);
      }
    };
  };
}
