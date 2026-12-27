<script lang="ts">
  import { toPoints, type Point } from "$lib/vitals/series";
  import HeatGradient from "./HeatGradient.svelte";

  let {
    series,
    max,
    height,
    cursor,
  }: {
    /** `color` is a CSS colour, or "heat" for CPU's steps by height. */
    series: { lines: Point[][]; color: string }[];
    max: number;
    height: number;
    /** Where the pointer reads, 0–1. */
    cursor: number | null;
  } = $props();

  const W = 338;
  const uid = $props.id();
  const heatId = `chart-${uid}`;

  const drawn = $derived(
    series.flatMap(({ lines, color }) =>
      lines.map((line) => ({
        points: toPoints(line, W, height, max, 2),
        from: line[0].x * W,
        to: line[line.length - 1].x * W,
        stroke: color === "heat" ? `url(#${heatId})` : color,
      })),
    ),
  );
</script>

<svg viewBox="0 0 {W} {height}" {height} preserveAspectRatio="none" aria-hidden="true">
  <defs><HeatGradient id={heatId} {height} /></defs>
  <path class="grid" d="M0,1.5H{W}M0,{height / 2}H{W}M0,{height - 0.5}H{W}" />
  {#each drawn as d, i (i)}
    <polygon points="{d.from},{height} {d.points} {d.to},{height}" fill={d.stroke} opacity=".14" />
    <polyline points={d.points} fill="none" stroke={d.stroke} stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" />
  {/each}
  {#if series.length > 1}<path class="grid base" d="M0,{height - 0.5}H{W}" />{/if}
  {#if cursor !== null}<path class="cursor" d="M{cursor * W},0V{height}" />{/if}
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
  svg * {
    vector-effect: non-scaling-stroke;
  }
  .grid {
    stroke: var(--line);
  }
  .base {
    stroke-width: 3;
  }
  .cursor {
    stroke: var(--fg);
    opacity: 0.55;
  }
</style>
