import type { Fact } from "./slot.svelte";

/** A part of a viewer's caption; `tone` colours it, and `changed` is short for "mod". */
export interface CaptionPart extends Fact {
  tone?: "" | "add" | "del" | "mod";
}
