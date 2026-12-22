import type { GraphOrder } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";

/** The last change of the graph's order: every open repo rebuilds its graph while it runs. */
export const graphOrderOp = $state<{ order: GraphOrder; seq: number; status: "idle" | "running" | "failed" }>({
  order: prefs.graphOrder,
  seq: 0,
  status: "idle",
});
