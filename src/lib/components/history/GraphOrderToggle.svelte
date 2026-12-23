<script lang="ts">
  import { setGraphOrder, type GraphOrder } from "$lib/api";
  import { graphOrderOp } from "$lib/graph/order.svelte";
  import { prefs, setGraphOrderPref } from "$lib/prefs.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";

  let { onerror }: { onerror: (err: unknown) => void } = $props();

  const options: { value: GraphOrder; label: string; title: string }[] = [
    { value: "date", label: "Date", title: "Date order: commits by time, branches interleaved" },
    { value: "ancestor", label: "Ancestor", title: "Ancestor order: each branch's commits kept together" },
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
      onerror(e);
    }
  }
</script>

<span class="order"><Seg label="Graph order" {options} value={prefs.graphOrder} onpick={choose} /></span>

<style>
  .order {
    display: inline-flex;
    text-transform: none;
    letter-spacing: 0;
    font-weight: 400;
    flex: none;
  }
  .order :global(.tbtn) {
    display: inline-block;
    align-content: center;
    height: 18px;
    padding: 0 6px;
    text-box: trim-both cap alphabetic;
  }
</style>
