<script lang="ts">
  import { prefs, setLfsPrefetch } from "$lib/prefs.svelte";
</script>

<h3>Background fetch</h3>
<div class="prefs">
  <label class="chk">
    <input type="checkbox" checked={prefs.lfsPrefetch} onchange={(e) => setLfsPrefetch(e.currentTarget.checked)} />
    <span>Also download the LFS files your branch's upstream brings, so pulling doesn't wait for them</span>
  </label>
  <p class="hint">Runs in the open tab every 2 minutes, after the fetch. A pull downloads whatever is still missing either way.</p>
</div>
