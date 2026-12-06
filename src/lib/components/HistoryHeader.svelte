<script lang="ts">
  import { untrack } from "svelte";
  import { fade } from "svelte/transition";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { FOLD_MS, foldBack, foldEase, foldX, reducedMotion } from "$lib/motion";
  import FindBar, { type FindHits } from "./FindBar.svelte";
  import GraphOrderToggle from "./GraphOrderToggle.svelte";
  import Icon from "./Icon.svelte";

  let {
    repoId,
    graphVersion,
    centerW,
    finding = $bindable(false),
    hits = $bindable<FindHits | null>(null),
    onfind,
    onreveal,
    onclosefind,
    onerror,
  }: {
    repoId: number;
    graphVersion: number;
    centerW: number;
    finding?: boolean;
    hits?: FindHits | null;
    onfind: () => void;
    onreveal: (row: number) => void;
    onclosefind: () => void;
    onerror: (message: string) => void;
  } = $props();

  let findBar = $state<ReturnType<typeof FindBar> | null>(null);
  export function focusFind() {
    findBar?.focus();
  }

  const centerFolds = {
    ct: new ReactiveHold(440, () => centerW),
    order: new ReactiveHold(340, () => centerW),
  };
  // An open find bar wants the room: the header sheds earlier, then the find bar's arrows, then the title.
  const findFolds = {
    ct: new ReactiveHold(560, () => centerW),
    order: new ReactiveHold(470, () => centerW),
    nav: new ReactiveHold(390, () => centerW),
    title: new ReactiveHold(320, () => centerW),
  };
  const ctOff = $derived(finding ? findFolds.ct.value : centerFolds.ct.value);
  const orderOff = $derived(finding ? findFolds.order.value : centerFolds.order.value);
  const findCompact = $derived(finding && findFolds.nav.value);
  const titleOff = $derived(finding && findFolds.title.value);

  /** The History header's width, and its pieces' natural widths (measured inside their fold clips). */
  let phW = $state(0);
  const headW = $state({ title: 0, ct: 0, order: 0 });
  const FIND_MAX = 440;
  const HEAD_GAP = 8;
  const HEAD_PAD = 20;
  /** The open find bar's width once the header's folds settle: what is left after the pieces that stay. */
  const findW = $derived.by(() => {
    const kept = (off: boolean, w: number) => (off ? 0 : w + HEAD_GAP);
    const left = kept(titleOff, headW.title) + kept(ctOff, headW.ct) + kept(orderOff, headW.order);
    return Math.max(0, Math.min(FIND_MAX, phW - HEAD_PAD - left));
  });
  // A closing find bar keeps the width it had, so its content doesn't shift while it folds away.
  let closingFindW = $state(0);
  $effect.pre(() => {
    if (finding) {
      closingFindW = findW;
    }
  });
  const findWShown = $derived(finding ? findW : closingFindW);
  /** The control eases only while opening, closing or a header piece folds; in a live resize it follows the edge. */
  let findEasing = $state(false);
  /** Closing find plays the opening backwards: the control and the header pieces coming back run `foldBack`. */
  let findBack = $state(false);
  let wasFinding = false;
  // Before the DOM update, so the transition is on when the width changes.
  $effect.pre(() => {
    void [titleOff, ctOff, orderOff];
    const nowFinding = finding;
    untrack(() => {
      findBack = wasFinding && !nowFinding;
      wasFinding = nowFinding;
    });
    findEasing = true;
    const timer = setTimeout(() => (findEasing = findBack = false), FOLD_MS + 40);
    return () => clearTimeout(timer);
  });
  const headFold = () => ({ easing: findBack ? foldBack : foldEase });
  const fadeMs = () => (reducedMotion() ? 0 : 120);
  // Closing plays opening backwards: the field stays while the control narrows, then swaps for the button.
  const lateFade = () => ({ duration: fadeMs(), delay: reducedMotion() ? 0 : FOLD_MS - fadeMs() });
</script>

<div class="ph" bind:clientWidth={phW}>
  {#if !titleOff}<span class="title" transition:foldX={headFold()}><span class="nat" bind:offsetWidth={headW.title}>History</span></span>{/if}
  {#if !ctOff}<span class="ct" transition:foldX={headFold()}><span class="nat" bind:offsetWidth={headW.ct}>· all branches</span></span>{/if}
  {#if !orderOff}<span class="ordwrap" transition:foldX={headFold()}
      ><span class="nat" bind:offsetWidth={headW.order}><GraphOrderToggle {onerror} /></span></span
    >{/if}
  <!-- One control anchored at the right: it widens leftward from the button to the find bar, which is laid out at its final width from the first frame. -->
  <span class="findctl" class:open={finding} class:easing={findEasing} class:back={findBack} style:--find-w="{findWShown}px">
    {#if finding}
      <span class="findpane" in:fade={{ duration: fadeMs() }} out:fade={lateFade()}>
        <FindBar
          bind:this={findBar}
          {repoId}
          {graphVersion}
          compact={findCompact}
          bind:hits
          {onreveal}
          onclose={onclosefind}
        />
      </span>
    {:else}
      <button class="bare findbtn" title="Find commits (Ctrl+F)" onclick={onfind} in:fade={lateFade()} out:fade={{ duration: fadeMs() }}
        ><Icon name="search" /> Find {#if !ctOff}<span class="k" transition:foldX>Ctrl+F</span>{/if}</button
      >
    {/if}
  </span>
</div>

<style>
  .ordwrap {
    display: inline-flex;
  }
  .title,
  .nat {
    display: inline-flex;
    align-items: center;
  }
  /* The find control: its right edge stays put and its width eases, so it grows leftward from the button.
     The header's folds close by the same amount at the same pace, so the row never overflows. */
  .findctl {
    position: relative;
    align-self: stretch;
    margin-left: auto;
    flex: 0 1 auto;
    min-width: 0;
    width: auto;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    overflow: hidden;
  }
  .findctl.easing {
    transition: width var(--fold);
  }
  /* foldBack: closing plays the opening's curve backwards. */
  .findctl.easing.back {
    transition-timing-function: var(--fold-back);
  }
  .findctl.open {
    width: var(--find-w);
  }
  /* Out of the flow, so the closed control's width is the button's alone and the transition starts there. */
  .findpane {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: var(--find-w);
    display: flex;
    align-items: center;
  }
  .findbtn .k {
    display: inline-block;
  }
  .findbtn {
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    height: auto;
    text-transform: none;
    letter-spacing: 0;
    cursor: default;
    padding: 0 4px;
    border-radius: 3px;
  }
  .findbtn:hover {
    background: var(--hover);
    color: var(--fg);
  }
</style>
