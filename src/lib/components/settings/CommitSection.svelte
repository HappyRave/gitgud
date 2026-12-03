<script lang="ts">
  import { prefs, setCommitHistory, type CommitHistory } from "$lib/prefs.svelte";
</script>

<h3>Commit messages</h3>
<div class="prefs">
  <label>
    <span>Up / Down recall</span>
    <select value={prefs.commitHistory} onchange={(e) => setCommitHistory(e.currentTarget.value as CommitHistory)}>
      <option value="global">Messages sent in any repo</option>
      <option value="repo">Messages sent in this repo</option>
    </select>
  </label>
  <p class="hint">In the commit box, Up on the first line steps back through messages you committed in gitgud, Down steps forward to what you were typing.</p>
</div>
