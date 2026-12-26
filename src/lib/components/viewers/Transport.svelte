<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    playing,
    time,
    span,
    clock,
    position = "Position",
    ontoggle,
    onseek,
    controls,
    marks,
    end,
  }: {
    playing: boolean;
    /** Seconds. */
    time: number;
    /** The whole length, in seconds. */
    span: number;
    /** The time as the viewer writes it. */
    clock: string;
    /** Names the position bar for assistive tech. */
    position?: string;
    ontoggle: () => void;
    onseek: (seconds: number) => void;
    /** Beside the play button. */
    controls?: Snippet;
    /** Drawn over the position bar. */
    marks?: Snippet;
    /** After the time. */
    end?: Snippet;
  } = $props();
</script>

<div class="transport">
  <button type="button" class="play" aria-label={playing ? "Pause" : "Play"} onclick={ontoggle}><Icon name={playing ? "pause" : "play"} /></button>
  {@render controls?.()}
  <div class="scrub">
    {@render marks?.()}
    <input
      type="range"
      min="0"
      max="1000"
      value={span ? Math.round((time / span) * 1000) : 0}
      aria-label={position}
      oninput={(e) => onseek((+e.currentTarget.value / 1000) * span)}
    />
  </div>
  <span class="time">{clock}</span>
  {@render end?.()}
</div>

<style>
  .transport {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
  }
  .play {
    width: 25px;
    height: 25px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--l0);
    color: var(--on-l0);
    font-size: 10px;
    cursor: default;
    flex: none;
  }
  .play:focus-visible {
    outline: 2px solid var(--fg);
  }
  .scrub {
    position: relative;
    flex: 1;
    display: flex;
    align-items: center;
    min-width: 40px;
  }
  .scrub input {
    width: 100%;
  }
  .time {
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
</style>
