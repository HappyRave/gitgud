<script lang="ts">
  import type { Point } from "$lib/motion";
  import { rail, type RailRow } from "$lib/rail";

  let { rows, points, head, radius = 5, class: cls = "" }: { rows: RailRow[]; points: Point[]; head: number; radius?: number; class?: string } = $props();

  const graph = $derived(rail(rows, points, head));
  const color = (lane: number) => (lane === 1 ? "var(--l1)" : "var(--l0)");
</script>

<svg class="rail {cls}" aria-hidden="true">
  {#each graph.paths as p, i (i)}
    <path d={p.d} stroke={color(p.lane)} stroke-dasharray={p.dashed ? "3 4" : undefined} />
  {/each}
  {#each graph.dots as d, i (i)}
    {#if d.wip}
      <circle cx={d.x} cy={d.y} r={radius} fill="var(--bg)" stroke="var(--l0)" stroke-width="2.5" stroke-dasharray="3 2.5" />
    {:else}
      <circle cx={d.x} cy={d.y} r={radius + 2} fill="var(--bg)" />
      <circle cx={d.x} cy={d.y} r={radius} fill={d.head ? "var(--l2)" : color(d.lane)} />
    {/if}
  {/each}
</svg>

<style>
  .rail {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    pointer-events: none;
  }

  path {
    fill: none;
    stroke-width: 3;
    stroke-linecap: round;
  }
</style>
