<script lang="ts">
  import { applyTheme } from "$lib/prefs.svelte";
  import CrashCard from "./CrashCard.svelte";
  import WindowControls from "./WindowControls.svelte";

  let { error }: { error: unknown } = $props();

  applyTheme();
</script>

<!-- The whole app is gone, its title bar too: the window must still move and close. -->
<div class="page">
  <header data-tauri-drag-region>
    <span class="name">gitgud</span>
    <WindowControls />
  </header>
  <main>
    <CrashCard
      title="gitgud hit a problem"
      text="Nothing in your repository changed. Reloading brings your tabs back."
      where="App"
      {error}
      reload="Reload gitgud"
      onreload={() => window.location.reload()}
    />
  </main>
</div>

<style>
  .page {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--panel);
  }
  header {
    display: flex;
    align-items: stretch;
    height: 33px;
    flex: none;
    padding-left: 12px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    user-select: none;
  }
  .name {
    flex: 1;
    align-self: center;
    font: 600 12.5px var(--body);
    pointer-events: none;
  }
  main {
    flex: 1;
    display: grid;
    place-items: center;
  }
</style>
