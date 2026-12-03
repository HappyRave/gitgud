import { createSubscriber } from "svelte/reactivity";

const subscribe = createSubscriber((update) => {
  addEventListener("resize", update);
  return () => removeEventListener("resize", update);
});

/** The window's inner size, read reactively (an effect or derived re-runs on resize). */
export const windowSize = {
  get width(): number {
    subscribe();
    return typeof window === "undefined" ? 1280 : window.innerWidth;
  },
  get height(): number {
    subscribe();
    return typeof window === "undefined" ? 800 : window.innerHeight;
  },
};
