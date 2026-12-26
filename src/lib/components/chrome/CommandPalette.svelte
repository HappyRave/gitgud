<script lang="ts">
  import { onMount } from "svelte";
  import { bestMatches, fuzzyScore } from "$lib/fuzzy";
  import { appCommands, type PaletteAppActions, type PaletteCommand } from "$lib/palette";
  import { PickList } from "$lib/pickList.svelte";
  import { type PaletteRepoActions, repoCommands } from "$lib/repo/palette";
  import Icon from "./Icon.svelte";
  import ModalShell from "./ModalShell.svelte";

  let {
    repo = null,
    onclose,
    ...app
  }: PaletteAppActions & {
    repo?: PaletteRepoActions | null;
    onclose: () => void;
  } = $props();

  /** A repo with thousands of branches would draw them all on each keystroke. */
  const BRANCH_CAP = 50;
  /** Lets an enabled command go before a disabled one that fits better. */
  const DISABLED_COST = 50;

  let query = $state("");
  let input = $state<HTMLInputElement | null>(null);
  /** The command that waits for its branch. */
  let step = $state.raw<PaletteCommand | null>(null);
  const stepTitle = $derived(step?.label.replace(/…$/, ""));

  const commands = $derived.by((): PaletteCommand[] => {
    if (!step) {
      return [...(repo ? repoCommands(repo) : []), ...appCommands(app)];
    }
    const { onbranch } = step;
    const branches = repo?.branches.filter((b) => !b.current) ?? [];
    return branches.map(({ name }) => ({ id: name, label: name, run: () => onbranch?.(name) }));
  });
  const shown = $derived(
    bestMatches(commands, (c) => {
      const score = fuzzyScore(c.git ? `${c.label} ${c.git}` : c.label, query);
      return score !== null && c.disabled ? score - DISABLED_COST : score;
    }).slice(0, step ? BRANCH_CAP : undefined),
  );
  const picks = new PickList(() => shown, choose, (c) => !c.disabled);

  onMount(() => {
    requestAnimationFrame(() => input?.focus());
  });

  function goTo(next: PaletteCommand | null) {
    step = next;
    query = "";
    picks.go(0);
  }

  function choose(command: PaletteCommand) {
    if (command.onbranch) {
      goTo(command);
      input?.focus();
      return;
    }
    onclose();
    command.run?.();
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Backspace" && step && query === "") {
      event.preventDefault();
      goTo(null);
    } else {
      picks.onkeydown(event);
    }
  }
</script>

<ModalShell label="Command palette" overlayClass="cmd-pal-overlay" cardClass="cmd-pal-card" onkeydown={onKeydown} {onclose}>
  <div class="search search-box">
    {#if step}
      <span class="step">{stepTitle} ›</span>
    {:else}
      <span aria-hidden="true">›</span>
    {/if}
    <input
      bind:this={input}
      type="text"
      bind:value={query}
      oninput={() => picks.go(0)}
      placeholder={step ? "Filter branch name… (Backspace to go back)" : "Type a command or git action…"}
      aria-label={step ? `Filter ${stepTitle}` : "Filter commands"}
    />
    <span class="ab"><Icon name="kEnter" /> run · Esc</span>
  </div>

  {#if shown.length === 0}
    <div class="empty ab">No matching {step ? "branches" : "commands"}</div>
  {:else}
    <ul class="list" role="listbox" aria-label={step ? "Branches" : "Commands"} {@attach picks.follow}>
      {#each shown as c, i (c.id)}
        <li>
          <button
            type="button"
            class="bare row"
            class:active={i === picks.at}
            disabled={c.disabled}
            role="option"
            aria-selected={i === picks.at}
            onmouseenter={() => c.disabled || picks.go(i)}
            onclick={() => choose(c)}
          >
            <span class="nm">{c.label}</span>
            {#if c.group}<span class="cgrp">{c.group}</span>{/if}
            {#if c.git}<code class="gitcmd">{c.git}</code>{/if}
            {#if c.hint}<span class="k">{c.hint}</span>{/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</ModalShell>

<style>
  :global(.overlay.cmd-pal-overlay) {
    padding-top: 11vh;
  }
  :global(.modal-card.cmd-pal-card) {
    width: min(640px, 92vw);
    overflow: hidden;
  }
  .step {
    font: 600 11.5px var(--body);
    color: var(--l0);
    background: var(--sel);
    padding: 2px 7px;
    border-radius: 4px;
    white-space: nowrap;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 4px;
    max-height: 360px;
    overflow: auto;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 24px;
    padding: 0 10px;
    border-radius: 6px;
    text-align: left;
  }
  .row:disabled {
    opacity: 0.45;
  }
  .row.active {
    background: var(--sel);
  }
  .cgrp {
    font: 500 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .nm {
    flex: 1;
    min-width: 0;
    overflow-x: clip;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 500 12.5px var(--body);
  }
  .gitcmd {
    font: 10.5px var(--mono);
    color: var(--muted);
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 0 5px;
    white-space: nowrap;
    /* The box goes around the whole letters, not just their capitals. */
    text-box: normal;
  }
  .empty {
    padding: 14px 12px;
  }
</style>
