<script lang="ts">
  import { onMount } from "svelte";
  import { overlapMainCheck, setOverlapMainCheck } from "$lib/api";
  import { prefs, setOverlapNotify } from "$lib/prefs.svelte";

  let {
    activeRepoId,
    activeRepoName,
    onerror,
  }: {
    activeRepoId: number | null;
    activeRepoName: string | null;
    onerror: (message: string | null) => void;
  } = $props();

  /** The overlap radar's main-branch check in the active repo; null until read. */
  let mainCheck = $state<boolean | null>(null);
  let loadError = $state<string | null>(null);

  async function setMainCheck(box: HTMLInputElement) {
    if (activeRepoId == null) {
      return;
    }
    const on = box.checked;
    try {
      await setOverlapMainCheck(activeRepoId, on);
      mainCheck = on;
    } catch (err) {
      box.checked = !on;
      onerror(String(err));
    }
  }

  onMount(() => {
    if (activeRepoId != null) {
      overlapMainCheck(activeRepoId).then(
        (on) => {
          loadError = null;
          mainCheck = on;
        },
        (err) => {
          loadError = String(err);
          onerror(loadError);
        },
      );
    }
  });
</script>

<h3>Overlap radar</h3>
<div class="prefs">
  <label class="chk">
    <input type="checkbox" checked={prefs.overlapNotify} onchange={(e) => setOverlapNotify(e.currentTarget.checked)} />
    <span>Windows notification when a file you're changing won't merge with the remote, while gitgud is in the background</span>
  </label>
  {#if activeRepoId != null && loadError}
    <p class="err" role="alert">{loadError}</p>
  {:else if activeRepoId != null && mainCheck != null}
    <label class="chk">
      <input type="checkbox" checked={mainCheck} onchange={(e) => setMainCheck(e.currentTarget)} />
      <span>Also check the main branch's last week in {activeRepoName ?? "this repository"}</span>
    </label>
    <p class="hint">Your upstream is always checked. Saved in this repository's local git config.</p>
  {:else if activeRepoId != null}
    <div class="chk" aria-busy="true"><input type="checkbox" disabled aria-hidden="true" /><span class="skel" style:width="320px"></span></div>
    <p class="hint"><span class="skel" style:width="380px"></span></p>
  {/if}
</div>
