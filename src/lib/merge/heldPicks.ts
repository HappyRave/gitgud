import { SvelteMap } from "svelte/reactivity";
import type { ConflictText, PropertyMerge } from "$lib/api";
import type { Choice } from "./property";
import type { Pick } from "./resolve";

/** A file's picks, with the version of its conflict they were made on. */
export class HeldPicks<Key, Value, Conflict> {
  readonly picks = new SvelteMap<Key, Value>();
  on: Conflict | null = null;
}

export type TextPicks = HeldPicks<number, Pick, ConflictText>;
export type PropertyPicks = HeldPicks<string, Choice, PropertyMerge>;

/** The picks not saved yet at one stop, by path, so that leaving a file keeps them. */
export class StopPicks {
  readonly #text = new Map<string, TextPicks>();
  readonly #property = new Map<string, PropertyPicks>();

  text(path: string): TextPicks {
    return heldIn(this.#text, path);
  }

  property(path: string): PropertyPicks {
    return heldIn(this.#property, path);
  }
}

function heldIn<Key, Value, Conflict>(
  files: Map<string, HeldPicks<Key, Value, Conflict>>,
  path: string,
): HeldPicks<Key, Value, Conflict> {
  let held = files.get(path);
  if (!held) {
    held = new HeldPicks();
    files.set(path, held);
  }
  return held;
}
