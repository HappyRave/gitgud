import { untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";

/** The open modals, the last one on top. A set, as an effect's cleanup would read an old value from a `$state` array. */
const stack = new SvelteSet<symbol>();

export function registerModal(isOpen: () => boolean): { readonly isTop: boolean } {
  const token = Symbol("modal");

  $effect(() => {
    if (!isOpen()) {
      return;
    }
    untrack(() => stack.add(token));
    return () => {
      stack.delete(token);
    };
  });

  return {
    get isTop() {
      return [...stack].at(-1) === token;
    },
  };
}

/** Whether any dialog, panel over the app or palette is open. */
export function anyModalOpen(): boolean {
  return stack.size > 0;
}

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not(:disabled)",
  "input:not(:disabled)",
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

function visibleFocusables(container: HTMLElement): HTMLElement[] {
  return [...container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)].filter((el) => {
    if (el.closest("[hidden], .shut, .off, [inert]")) {
      return false;
    }
    const style = typeof getComputedStyle === "function" ? getComputedStyle(el) : null;
    return !style || (style.display !== "none" && style.visibility !== "hidden");
  });
}

export function useFocusTrap(getEl: () => HTMLElement | null, isOpen: () => boolean) {
  $effect(() => {
    if (!isOpen()) {
      return;
    }
    const el = getEl();
    if (!el) {
      return;
    }
    const previouslyFocused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // Keys pressed before the first Tab would still act on what's behind.
    if (!el.contains(document.activeElement)) {
      el.focus({ preventScroll: true });
    }

    function onKeydown(event: KeyboardEvent) {
      if (event.key !== "Tab" || !el) {
        return;
      }
      const items = visibleFocusables(el);
      if (items.length === 0) {
        event.preventDefault();
        el.focus();
        return;
      }
      const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const idx = active ? items.indexOf(active) : -1;
      event.preventDefault();
      if (event.shiftKey) {
        const next = idx <= 0 ? items[items.length - 1] : items[idx - 1];
        next.focus();
      } else {
        const next = idx === -1 || idx >= items.length - 1 ? items[0] : items[idx + 1];
        next.focus();
      }
    }

    el.addEventListener("keydown", onKeydown);
    return () => {
      el.removeEventListener("keydown", onKeydown);
      if (
        previouslyFocused &&
        previouslyFocused.isConnected &&
        previouslyFocused !== document.body &&
        (document.activeElement === document.body || el.contains(document.activeElement))
      ) {
        previouslyFocused.focus();
      }
    };
  });
}
