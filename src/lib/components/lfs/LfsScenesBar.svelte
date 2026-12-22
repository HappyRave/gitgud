<script lang="ts">
  import type { LfsPlan, SceneShare } from "$lib/api";
  import { stem } from "$lib/lfs/partial";
  import { formatBytes } from "$lib/text";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import SuggestInput from "$lib/components/chrome/SuggestInput.svelte";

  let {
    plan,
    chips,
    sceneChoices,
    onswitch,
    onremove,
    onadd,
  }: {
    plan: LfsPlan;
    chips: { chips: SceneShare[]; offers: SceneShare[] };
    sceneChoices: string[];
    onswitch: (scene: SceneShare, on: boolean) => void;
    onremove: (path: string) => void;
    onadd: (path: string) => void;
  } = $props();

  let adding = $state<string | null>(null);

  function addScene(event: SubmitEvent) {
    event.preventDefault();
    const path = adding?.trim();
    if (path) {
      onadd(path);
    }
    adding = null;
  }
</script>

<section class="scenes" aria-label="Your scenes">
  <div class="hd">Your scenes<span class="r mu">switch one off to stop following it</span></div>
  <div class="sc">
    {#each chips.chips as s (s.path)}
      <span class="scn" class:off={!s.on} title={s.path}>
        <button type="button" class="tg" role="switch" aria-checked={s.on} aria-label="Follow {stem(s.path)}" onclick={() => onswitch(s, !s.on)}></button>
        {stem(s.path)}
        {#if s.edited}<span class="chip w">edited</span>{/if}
        <span class="s">{s.on ? "" : "+"}{formatBytes(s.alone.bytes)}</span>
        {#if !s.on && !s.build && !s.open}
          <button type="button" class="x" aria-label="Remove {stem(s.path)}" onclick={() => onremove(s.path)}><Icon name="close" /></button>
        {/if}
      </span>
    {/each}
    {#each chips.offers as s (s.path)}
      <button type="button" class="scn offer" title={s.path} onclick={() => onswitch(s, true)}>
        Open in Unity: {stem(s.path)} · follow? <span class="s">+{formatBytes(s.alone.bytes)}</span>
      </button>
    {/each}
    {#if adding === null}
      <button type="button" class="scn add" onclick={() => (adding = "")}>+ Add a scene</button>
    {:else}
      <form class="addf" onsubmit={addScene}>
        <SuggestInput bind:value={adding} suggestions={sceneChoices} label="Add a scene or prefab" placeholder="Scene or prefab path…" />
        <button type="submit" class="sm" disabled={!adding.trim()}>Add</button>
        <button type="button" class="sm" onclick={() => (adding = null)}>Cancel</button>
      </form>
    {/if}
  </div>
  {#if plan.missing.length}
    <p class="warn">Not in the repo: {plan.missing.join(", ")}</p>
  {/if}
</section>

<style>
  .mu {
    color: var(--muted);
  }
  .scenes {
    border-top: 1px solid var(--line);
    padding-top: 8px;
    min-width: 0;
  }
  .hd {
    display: flex;
    font: 600 10px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
    margin-bottom: 6px;
  }
  .hd .r {
    margin-left: auto;
    text-transform: none;
    letter-spacing: 0;
    font: 11.5px var(--body);
  }
  .sc {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .scn {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    padding: 3px 8px 3px 4px;
    border: 1px solid var(--line);
    border-radius: 14px;
    font-size: 12px;
    background: var(--bg);
    color: var(--fg);
  }
  .scn .s {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .scn.off {
    color: var(--muted);
  }
  .scn.add {
    border-style: dashed;
    color: var(--muted);
    padding-left: 8px;
    cursor: default;
  }
  .scn.offer {
    border-color: var(--warn-ink);
    background: var(--warn);
    color: var(--warn-ink);
    padding-left: 8px;
    cursor: default;
  }
  .tg {
    width: 24px;
    height: 14px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: var(--lfs-scenes);
    position: relative;
    cursor: default;
  }
  .tg::after {
    content: "";
    position: absolute;
    top: 2px;
    right: 2px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--panel);
  }
  .scn.off .tg {
    background: var(--line);
  }
  .scn.off .tg::after {
    right: auto;
    left: 2px;
    background: var(--muted);
  }
  .x {
    padding: 0 2px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  .addf {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    min-width: 320px;
  }
  .warn {
    margin: 4px 0 0;
    color: var(--warn-ink);
    font-size: 11.5px;
  }
</style>
