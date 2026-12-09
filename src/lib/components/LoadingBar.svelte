<script lang="ts">
  /**
   * `wide`: a fixed width with the bar at its right end, for labels that change while it shows.
   * `stacked`: the label on its own line over a full-width bar, for a panel rather than a strip.
   */
  let {
    label,
    value = null,
    wide = false,
    stacked = false,
  }: { label: string; value?: number | null; wide?: boolean; stacked?: boolean } = $props();
  // Nothing counted yet sweeps too: an empty bar reads as stuck.
  const pct = $derived.by(() => {
    const p = value === null ? 0 : Math.round(Math.min(1, value) * 100);
    return p > 0 ? p : null;
  });
</script>

<span
  class="loading"
  class:wide
  class:stacked
  role="progressbar"
  aria-label={label}
  aria-valuemin={pct === null ? undefined : 0}
  aria-valuemax={pct === null ? undefined : 100}
  aria-valuenow={pct ?? undefined}
>
  <span class="label" title={label}>{label}</span>
  <span class="bar" class:job-sweep={pct === null} aria-hidden="true">{#if pct !== null}<i style:width="{pct}%"></i>{/if}</span>
</span>

<style>
  /* Quick work finishes before this fades in, so it doesn't flash. */
  .loading {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    max-width: 100%;
    color: var(--fg);
    animation: show 0s 120ms both;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }
  .wide {
    width: min(360px, 100%);
  }
  .wide .label {
    flex: 1;
  }
  .stacked {
    display: grid;
    gap: 6px;
    width: 100%;
  }
  .stacked .label {
    white-space: normal;
  }
  .stacked .bar {
    width: 100%;
  }
  @keyframes show {
    from {
      visibility: hidden;
    }
  }
  .bar {
    flex: none;
    width: 120px;
    height: 5px;
    border-radius: 3px;
    background-color: var(--line);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--l0);
    transition: width 0.15s linear;
  }
</style>
