import { type Component, mount, unmount } from "svelte";

/**
 * Mounts `component` with props a test changes one at a time, as a parent's state would:
 * testing-library's `rerender` re-fires every prop, so it can't show what a single change reruns.
 */
export function mountLive<P extends Record<string, unknown>>(component: Component<P>, initial: P) {
  const props = $state(initial);
  const target = document.body.appendChild(document.createElement("div"));
  const instance = mount(component, { target, props });
  return {
    props,
    destroy() {
      void unmount(instance);
      target.remove();
    },
  };
}
