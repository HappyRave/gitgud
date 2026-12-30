<script lang="ts">
  import { onMount } from "svelte";
  import { overlapMainCheck, setOverlapMainCheck } from "$lib/api";
  import { prefs, setOverlapNotify } from "$lib/prefs.svelte";

  let {
    activeRepoId,
    onerror,
  }: {
    activeRepoId: number | null;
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
    <span>Notify in the background when a modified file conflicts with the remote</span>
  </label>
  {#if activeRepoId != null && loadError}
    <p class="err" role="alert">{loadError}</p>
  {:else if activeRepoId != null && mainCheck != null}
    <label class="chk">
      <input type="checkbox" checked={mainCheck} onchange={(e) => setMainCheck(e.currentTarget)} />
      <span>Also check the last 7 days of the main branch (this repository)</span>
    </label>
    <p class="hint">The upstream is always checked. Stored in the repository's local git config.</p>
  {:else if activeRepoId != null}
    <div class="chk" aria-busy="true"><input type="checkbox" disabled aria-hidden="true" /><span class="skel" style:width="320px"></span></div>
    <p class="hint"><span class="skel" style:width="380px"></span></p>
  {/if}
</div>
