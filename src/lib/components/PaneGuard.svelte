<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import CrashCard from "./CrashCard.svelte";

  let {
    what,
    class: className = "",
    of = null,
    text = "Something in it broke. The rest of gitgud still works, and Ctrl+Z still undoes.",
    onclose,
    children,
  }: {
    text?: string;
    /** The pane's name in a sentence: "The op log". */
    what: string;
    /** For the card's place in the layout, when the pane's own root has one. */
    class?: string;
    /** What the pane shows: another one tries again by itself. */
    of?: unknown;
    /** For a dialog: its card floats, and can be closed. */
    onclose?: () => void;
    children: Snippet;
  } = $props();

  let broken = $state.raw<{ of: unknown; reset: () => void } | null>(null);

  function again() {
    const reset = broken?.reset;
    broken = null;
    reset?.();
  }

  $effect(() => {
    if (broken && broken.of !== of) {
      untrack(again);
    }
  });
</script>

<svelte:boundary
  onerror={(err, reset) => {
    console.error(`${what} broke:`, err);
    broken = { of: untrack(() => of), reset };
  }}
>
  {@render children()}
  {#snippet failed(error)}
    <div class="broken {className}" class:overlay={onclose} class:inline={!onclose}>
      <div class={onclose ? "modal-card" : "here"}>
        <CrashCard
          title="{what} can't be shown"
          {text}
          where={what.replace(/^The (.)/, (_, c: string) => c.toUpperCase())}
          {error}
          reload={onclose ? "Open it again" : "Reload this pane"}
          onreload={again}
          onclose={onclose &&
            (() => {
              onclose();
              again();
            })}
        />
      </div>
    </div>
  {/snippet}
</svelte:boundary>

<style>
  .inline {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: grid;
    place-items: center;
    overflow: auto;
    background: var(--panel);
  }
  .here {
    max-width: 100%;
  }
</style>
