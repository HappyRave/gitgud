import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/svelte";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, vi } from "vitest";
import { prefs } from "$lib/prefs.svelte";
import { fakeContext } from "./canvas";
import { takeUnmocked } from "./ipc";

/** The default second is too short for a page test while every core is busy. */
const WAIT_MS = 5000;
configure({ asyncUtilTimeout: WAIT_MS });
const waitFor = vi.waitFor;
vi.waitFor = (check, options) => waitFor(check, typeof options === "number" ? options : { timeout: WAIT_MS, ...options });

HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement & { __fake?: unknown }) {
  this.__fake ??= fakeContext();
  return this.__fake;
} as typeof HTMLCanvasElement.prototype.getContext;

// jsdom plays nothing, and prints an error for each call.
HTMLMediaElement.prototype.load = () => {};
HTMLMediaElement.prototype.pause = () => {};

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

const defaultPrefs = JSON.stringify(prefs);

let errors: string[] = [];
const printError = console.error;
console.error = (...args: unknown[]) => {
  errors.push(args.map(String).join(" "));
  printError(...args);
};

// Unmount first: components unsubscribe from mocked events on destroy.
afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
  localStorage.clear();
  Object.assign(prefs, JSON.parse(defaultPrefs));
  const unmocked = takeUnmocked();
  const logged = errors;
  errors = [];
  if (unmocked.length) {
    throw new Error(`commands called without a mock: ${unmocked.join(", ")} (add them to mockCommands)`);
  }
  if (logged.length) {
    throw new Error(`console.error was called (spy on it when the test expects it): ${logged.join("\n")}`);
  }
});
