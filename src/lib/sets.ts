/** Toggles `value` inside a mutable Set or SvelteSet and returns whether it is now present. */
export function toggleSet<T>(set: Set<T>, value: T): boolean {
  if (set.has(value)) {
    set.delete(value);
    return false;
  }
  set.add(value);
  return true;
}

/** Returns a new Set with `value` toggled (for `$state.raw` or immutable state updates). */
export function toggledSet<T>(set: ReadonlySet<T>, value: T): Set<T> {
  const next = new Set(set);
  toggleSet(next, value);
  return next;
}
