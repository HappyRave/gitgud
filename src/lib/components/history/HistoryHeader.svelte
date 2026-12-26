<script lang="ts">
  import { slide } from "svelte/transition";
  import { FOLD_MS, foldEase, reducedMotion } from "$lib/motion";
  import FindBar, { type FindHits } from "./FindBar.svelte";
  import GraphOrderToggle from "./GraphOrderToggle.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    repoId,
    graphVersion,
    finding = $bindable(false),
    hits = $bindable<FindHits | null>(null),
    onfind,
    onreveal,
    onclosefind,
    onerror,
  }: {
    repoId: number;
    graphVersion: number;
    finding?: boolean;
    hits?: FindHits | null;
    onfind: () => void;
    onreveal: (row: number) => void;
    onclosefind: () => void;
    onerror: (err: unknown) => void;
  } = $props();

  let findBar = $state<ReturnType<typeof FindBar> | null>(null);
  export function focusFind() {
    findBar?.focus();
  }
</script>

<div class="ph" class:finding>
  <span class="title tuck">History</span>
  <span class="ct tuck">· all branches</span>
  <span class="ordwrap tuck"><GraphOrderToggle {onerror} /></span>
  {#if finding}
    <div class="findwrap" transition:slide={{ axis: "x", duration: reducedMotion() ? 0 : FOLD_MS, easing: foldEase }}>
      <FindBar
        bind:this={findBar}
        {repoId}
        {graphVersion}
        bind:hits
        {onreveal}
        onclose={onclosefind}
      />
    </div>
  {:else}
    <button class="bare findbtn" title="Find commits (Ctrl+F)" onclick={onfind}
      ><Icon name="search" /> <span>Find</span> <span class="k tuck">Ctrl+F</span></button
    >
  {/if}
</div>

<style>
  .ph {
    container-type: inline-size;
  }
  .title,
  .ordwrap {
    flex: none;
    display: inline-flex;
    align-items: center;
  }
  /* Folds whole, never ellipsized. */
  .ct {
    overflow-x: clip;
  }
  .findwrap {
    margin-left: auto;
    flex: 1 1 auto;
    max-width: 440px;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: flex-end;
  }
  .findbtn .k {
    display: inline-block;
    opacity: 1;
  }
  .findbtn {
    margin-left: auto;
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    text-transform: none;
    letter-spacing: 0;
    padding: 0 4px;
    border-radius: 3px;
  }
  .findbtn:hover {
    background: var(--hover);
    color: var(--fg);
  }
  @container (max-width: 559px) {
    .ph.finding .ct {
      width: 0;
      margin-right: -8px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
  }
  @container (max-width: 469px) {
    .ph.finding .ordwrap {
      width: 0;
      margin-right: -8px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
  }
  @container (max-width: 439px) {
    .ct {
      width: 0;
      margin-right: -8px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
    .findbtn .k {
      width: 0;
      margin-left: -5px;
      opacity: 0;
      visibility: hidden;
    }
  }
  @container (max-width: 389px) {
    .ph.finding :global(.navs) {
      width: 0;
      margin-right: -4px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
  }
  @container (max-width: 339px) {
    .ordwrap {
      width: 0;
      margin-right: -8px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
  }
  @container (max-width: 319px) {
    .ph.finding .title {
      width: 0;
      margin-right: -8px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
    }
  }
</style>
