<script lang="ts">
  import { explainError, type FixId } from "$lib/errors";
  import type { Failure } from "$lib/failure";
  import Icon from "./Icon.svelte";

  let {
    error,
    onfix,
    fixes,
    retry = null,
    onlog,
    ondismiss,
    instead = null,
  }: {
    error: Failure;
    /** Says what failed and offers ways out, in place of what `error` alone tells. */
    instead?: { title: string; text: string; actions: { label: string; run: () => void; primary?: boolean }[] } | null;
    onfix?: (fix: FixId) => void;
    /** The fixes `onfix` can do here; others are left out. All when not given. */
    fixes?: readonly FixId[];
    /** Runs the failed network action again. */
    retry?: { label: string; run: () => void } | null;
    /** Opens the failed job's log, which holds git's own words. */
    onlog?: () => void;
    ondismiss?: () => void;
  } = $props();

  const explained = $derived(explainError(error));
  const fix = $derived.by(() => {
    const offered = explained.fix;
    if (offered?.id === "retry") {
      return retry;
    }
    return onfix && offered && (!fixes || fixes.includes(offered.id)) ? { label: offered.label, run: () => onfix(offered.id) } : null;
  });
  const raw = $derived(error.message.trim() !== explained.explanation ? error.message.trim() : "");
  let showRaw = $state(false);
</script>

<div class="errbar" role="alert">
  <div class="head">
    <span class="what">
      <strong class="title">{instead?.title ?? explained.title}</strong>
      {#if explained.concept && !instead}
        <span class="concept">{explained.concept}</span>
      {/if}
      <span class="exp">{instead?.text ?? explained.explanation}</span>
    </span>
    {#if onlog}
      <button type="button" class="xs" onclick={onlog}>Show log</button>
    {:else if raw}
      <button type="button" class="xs" aria-expanded={showRaw} onclick={() => (showRaw = !showRaw)}>Details</button>
    {/if}
    {#if instead}
      {#each instead.actions as a (a.label)}
        <button type="button" class="xs" class:pri={a.primary} onclick={a.run}>{a.label}</button>
      {/each}
    {:else if fix}
      <button type="button" class="pri xs" onclick={fix.run}>{fix.label}</button>
    {/if}
    {#if ondismiss}
      <button type="button" class="bare x" aria-label="Dismiss" title="Dismiss" onclick={ondismiss}><Icon name="close" /></button>
    {/if}
  </div>
  {#if showRaw && raw && !onlog}<pre>{raw}</pre>{/if}
</div>

<style>
  .errbar {
    padding: 5px 12px;
    background: var(--bad);
    color: var(--bad-ink);
    border-bottom: 1px solid var(--line);
    flex: none;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    font: 12px/1.35 var(--body);
  }
  .head button {
    flex: none;
  }
  .what {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .concept {
    font: 600 10px var(--mono);
    padding: 1px 5px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--bad-ink) 14%, transparent);
  }
  .exp {
    color: var(--fg);
  }
  .exp::before {
    content: "· ";
  }
  pre {
    margin: 5px 0 1px;
    padding: 6px 8px;
    border-radius: 4px;
    background: color-mix(in srgb, var(--panel) 65%, transparent);
    color: var(--fg);
    font: 11px/1.4 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 160px;
    overflow: auto;
  }
  .x {
    padding: 2px 6px;
    border-radius: 4px;
    flex: none;
  }
  .x:hover {
    background: color-mix(in srgb, var(--bad-ink) 14%, transparent);
  }
</style>
