import { onDestroy } from "svelte";

/**
 * Ends an event subscription with the component, even when `listen()` resolves after it is
 * gone. Call during component setup.
 */
export function listenWhileMounted(subscription: Promise<() => void>): void {
  let stop: (() => void) | null = null;
  let destroyed = false;
  subscription.then(
    (unlisten) => (destroyed ? unlisten() : (stop = unlisten)),
    (err) => console.error("listen:", err),
  );
  onDestroy(() => {
    destroyed = true;
    stop?.();
  });
}
