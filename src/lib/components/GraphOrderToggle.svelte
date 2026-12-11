<script lang="ts">
  import { setGraphOrder, type GraphOrder } from "$lib/api";
  import { capFit, snapTop } from "$lib/capFit";
  import { graphOrderOp, prefs, setGraphOrderPref } from "$lib/prefs.svelte";

  let { onerror }: { onerror: (message: string) => void } = $props();

  const options: { order: GraphOrder; label: string; title: string }[] = [
    { order: "date", label: "Date", title: "Date order: commits by time, branches interleaved" },
    { order: "ancestor", label: "Ancestor", title: "Ancestor order: each branch's commits kept together" },
  ];

  async function choose(order: GraphOrder) {
    if (order === prefs.graphOrder) {
      return;
    }
    const prev = prefs.graphOrder;
    const seq = ++graphOrderOp.seq;
    graphOrderOp.order = order;
    graphOrderOp.status = "running";
    setGraphOrderPref(order);
    try {
      await setGraphOrder(order);
      if (graphOrderOp.seq === seq) {
        graphOrderOp.status = "idle";
      }
    } catch (e) {
      if (graphOrderOp.seq === seq) {
        setGraphOrderPref(prev);
        graphOrderOp.order = prev;
        graphOrderOp.status = "failed";
      }
      onerror(String(e));
    }
  }
</script>

<span class="seg order" {@attach snapTop} role="group" aria-label="Graph order">
  {#each options as o (o.order)}
    <button type="button" class="tbtn" {@attach capFit(18)} class:on={prefs.graphOrder === o.order} aria-pressed={prefs.graphOrder === o.order} title={o.title} onclick={() => choose(o.order)}
      >{o.label}</button
    >
  {/each}
</span>

<style>
  .order {
    text-transform: none;
    letter-spacing: 0;
    font-weight: 400;
    flex: none;
  }
  .tbtn {
    padding: 0 6px;
    line-height: 16px;
  }
</style>
