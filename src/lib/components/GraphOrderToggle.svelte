<script lang="ts">
  import { setGraphOrder, type GraphOrder } from "$lib/api";
  import { prefs, setGraphOrderPref } from "$lib/prefs.svelte";

  let { onerror }: { onerror: (message: string) => void } = $props();

  const options: { order: GraphOrder; label: string; title: string }[] = [
    { order: "date", label: "Date", title: "Date order: commits by time, branches interleaved" },
    { order: "ancestor", label: "Ancestor", title: "Ancestor order: each branch's commits kept together" },
  ];

  async function choose(order: GraphOrder) {
    if (order === prefs.graphOrder) {
      return;
    }
    setGraphOrderPref(order);
    try {
      await setGraphOrder(order);
    } catch (e) {
      onerror(String(e));
    }
  }
</script>

<span class="order" role="group" aria-label="Graph order">
  {#each options as o (o.order)}
    <button type="button" class:on={prefs.graphOrder === o.order} aria-pressed={prefs.graphOrder === o.order} title={o.title} onclick={() => choose(o.order)}
      >{o.label}</button
    >
  {/each}
</span>

<style>
  .order {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 4px;
    overflow: hidden;
    text-transform: none;
    letter-spacing: 0;
    font-weight: 400;
    flex: none;
  }
  button {
    all: unset;
    padding: 0 6px;
    line-height: 16px;
    cursor: default;
  }
  button:hover {
    background: var(--hover);
    color: var(--fg);
  }
  button.on {
    background: var(--hover);
    color: var(--fg);
  }
</style>
