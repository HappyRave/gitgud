import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/svelte";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach } from "vitest";
import { fakeContext } from "./canvas";
import { takeUnmocked } from "./ipc";

// The default second is too short for a page test while every core is busy.
configure({ asyncUtilTimeout: 5000 });

HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement & { __fake?: unknown }) {
  this.__fake ??= fakeContext();
  return this.__fake;
} as typeof HTMLCanvasElement.prototype.getContext;

// jsdom has no layout observers; the 3D viewer only needs them to exist.
class NoopObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= NoopObserver as unknown as typeof ResizeObserver;
globalThis.IntersectionObserver ??= NoopObserver as unknown as typeof IntersectionObserver;

// jsdom has no Web Animations: Svelte's transitions (the R15 folds) finish at once.
if (typeof Element.prototype.animate !== "function") {
  Element.prototype.animate = function () {
    const animation = {
      onfinish: null as (() => void) | null,
      currentTime: 0,
      playState: "finished",
      finished: Promise.resolve(),
      cancel() {},
      finish() {},
      play() {},
      pause() {},
      reverse() {},
    };
    queueMicrotask(() => animation.onfinish?.());
    return animation as unknown as Animation;
  };
  Element.prototype.getAnimations = () => [];
}

// Unmount first: components unsubscribe from mocked events on destroy.
afterEach(() => {
  cleanup();
  clearMocks();
  const unmocked = takeUnmocked();
  if (unmocked.length) {
    throw new Error(`commands called without a mock: ${unmocked.join(", ")} (add them to mockCommands)`);
  }
});
