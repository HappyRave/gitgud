<script lang="ts">
  import { onMount } from "svelte";
  import { launchTools, type LaunchTools } from "$lib/api";
  import { EDITOR_NAME, TERMINAL_NAME } from "$lib/launch";
  import { EDITORS, prefs, setEditor, setTerminal, TERMINALS, type EditorChoice, type TerminalChoice } from "$lib/prefs.svelte";

  let tools = $state<LaunchTools | null>(null);

  /** " (not found)" after a terminal or editor this machine doesn't have. */
  function installedNote(choice: TerminalChoice | EditorChoice): string {
    if (!tools) {
      return "";
    }
    const found: Partial<Record<TerminalChoice | EditorChoice, boolean>> = {
      windowsTerminal: tools.windowsTerminal,
      gitBash: tools.gitBash,
      vsCode: tools.vsCode,
      rider: tools.rider,
      visualStudio: tools.visualStudio,
    };
    if (found[choice] !== false) {
      return "";
    }
    return choice === "windowsTerminal" ? " (not found: PowerShell instead)" : " (not found)";
  }

  onMount(() => {
    launchTools().then(
      (t) => (tools = t),
      (err) => console.error("terminal & editor detection:", err),
    );
  });
</script>

<h3>Terminal &amp; editor</h3>
<div class="prefs">
  <label>
    <span>Open terminal with</span>
    <select value={prefs.terminal} onchange={(e) => setTerminal(e.currentTarget.value as TerminalChoice)}>
      {#each TERMINALS as t (t)}
        <option value={t}>{TERMINAL_NAME[t]}{installedNote(t)}</option>
      {/each}
    </select>
  </label>
  <label>
    <span>Open in editor with</span>
    <select value={prefs.editor} onchange={(e) => setEditor(e.currentTarget.value as EditorChoice)}>
      {#each EDITORS as ed (ed)}
        <option value={ed}>{ed === "custom" ? "Another program…" : EDITOR_NAME[ed]}{installedNote(ed)}</option>
      {/each}
    </select>
  </label>
  {#if prefs.editor === "custom"}
    <label>
      <span>Program</span>
      <input
        class="mono"
        value={prefs.editorProgram}
        placeholder="C:\Program Files\Notepad++\notepad++.exe"
        onchange={(e) => setEditor("custom", e.currentTarget.value)}
      />
    </label>
  {/if}
</div>
