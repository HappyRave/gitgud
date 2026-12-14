const STEP: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

/** Arrow keys in any `role="radiogroup"` of buttons pick the next one, as its role promises. Captured,
 *  so the pane around the switch doesn't move its own selection. Returns the uninstall. */
export function installRadioKeys(root: Document | HTMLElement): () => void {
  const onKey = (event: Event) => {
    const { key, target, ctrlKey, altKey, metaKey, shiftKey } = event as KeyboardEvent;
    const by = STEP[key];
    if (!by || ctrlKey || altKey || metaKey || shiftKey || !(target instanceof HTMLButtonElement) || target.role !== "radio") {
      return;
    }
    const radios = [...(target.closest("[role=radiogroup]")?.querySelectorAll<HTMLButtonElement>("[role=radio]:not(:disabled)") ?? [])];
    event.preventDefault();
    event.stopPropagation();
    const next = radios[(radios.indexOf(target) + by + radios.length) % radios.length];
    next?.focus();
    next?.click();
  };
  root.addEventListener("keydown", onKey, true);
  return () => root.removeEventListener("keydown", onKey, true);
}
