<script lang="ts">
  import { prefs, setVolume } from "$lib/prefs.svelte";
</script>

<input type="range" min="0" max="1" step="0.01" value={prefs.volume} aria-label="Volume" oninput={(e) => setVolume(+e.currentTarget.value)} />

<style>
  input {
    width: 70px;
  }
</style>
