<script lang="ts">
  import { cpuLevel, toPoints, type Point } from "$lib/vitals/series";
  import HeatGradient from "./HeatGradient.svelte";

  let {
    lines,
    max,
    color = "heat",
    live = false,
  }: {
    lines: Point[][];
    max: number;
    /** A CSS colour, or CPU's steps by height. */
    color?: string;
    /** A halo on the last sample. */
    live?: boolean;
  } = $props();

  const W = 34;
  const H = 13;
  const PLOT = W - 3;
  const DOT = { "": "var(--l2)", hot: "var(--l4)", burn: "var(--l1)" };
  const uid = $props.id();
  const heatId = `trace-${uid}`;

  const heat = $derived(color === "heat");
  const stroke = $derived(heat ? `url(#${heatId})` : color);
  const drawn = $derived(lines.map((line) => ({ line, points: toPoints(line, PLOT, H, max, 2) })));
  const last = $derived(lines.at(-1)?.at(-1));
  const end = $derived(last && toPoints([last], PLOT, H, max, 2).split(" ")[0].split(","));
  const dot = $derived(heat ? DOT[cpuLevel(last?.value ?? 0)] : color);
</script>

<svg width={W} height={H} viewBox="0 0 {W} {H}" aria-hidden="true">
  {#if heat}<defs><HeatGradient id={heatId} height={H} /></defs>{/if}
  <path d="M0,{H - 0.5}H{PLOT}" stroke="var(--line)" />
  {#each drawn as { line, points }, i (i)}
    <polygon points="{line[0].x * PLOT},{H} {points} {line[line.length - 1].x * PLOT},{H}" fill={stroke} opacity=".22" />
    <polyline {points} fill="none" {stroke} stroke-width="1.3" stroke-linejoin="round" stroke-linecap="round" />
  {/each}
  {#if end}
    {#if live}<circle class="halo" cx={end[0]} cy={end[1]} r="2" fill={dot} />{/if}
    <circle cx={end[0]} cy={end[1]} r="1.6" fill={dot} />
  {/if}
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
  .halo {
    animation: halo 1.4s ease-out infinite;
  }
  @keyframes halo {
    from {
      opacity: 0.5;
      r: 2px;
    }
    to {
      opacity: 0;
      r: 6px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .halo {
      display: none;
    }
  }
</style>
