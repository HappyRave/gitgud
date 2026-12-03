import { untrack } from "svelte";
import type { LayoutMorph } from "./layoutMorph";

const UNSET = Symbol();

/**
 * Plays `morph` whenever `key` changes after the first run: captured before the DOM update, played
 * after it. A null key means "no motion here" (another view took over): the morph stops.
 */
export function morphOnChange(morph: LayoutMorph, key: () => string | boolean | null): void {
  let last: unknown = UNSET;
  $effect.pre(() => {
    const k = key();
    untrack(() => {
      if (last !== UNSET && last !== null && k !== null && k !== last) {
        morph.capture();
      }
    });
  });
  $effect(() => {
    const k = key();
    untrack(() => {
      if (last !== UNSET && k !== last) {
        if (k === null || last === null) {
          morph.stop();
        } else {
          morph.play();
        }
      }
      last = k;
    });
  });
  $effect(() => () => morph.stop());
}
