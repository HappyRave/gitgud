<script lang="ts">
  import { agentSetup } from "$lib/api";
  import { Action } from "./action.svelte";

  let {
    repoId,
    onerror,
  }: {
    repoId: number;
    onerror: (message: string | null) => void;
  } = $props();

  let target = $state<"claude" | "codex" | "cursor" | "generic">("claude");
  let withHooks = $state(false);
  let wrotePath = $state<string | null>(null);
  const writing = new Action((m) => onerror(m));

  function write() {
    wrotePath = null;
    writing.run(async () => {
      wrotePath = await agentSetup(repoId, target, target === "claude" && withHooks);
    });
  }
</script>

<h3>Coding Agents (CLI / MCP)</h3>
<div class="row">
  <label class="lbl">
    <span>Target</span>
    <select aria-label="Agent target" bind:value={target}>
      <option value="claude">Claude Code</option>
      <option value="codex">Codex</option>
      <option value="cursor">Cursor</option>
      <option value="generic">Generic</option>
    </select>
  </label>
  <button type="button" disabled={writing.running} onclick={write}>
    {writing.running ? "Writing…" : "Write agent instructions"}
  </button>
  {#if wrotePath}
    <span class="ok">Wrote {wrotePath}</span>
  {/if}
</div>
{#if target === "claude"}
  <label class="chk">
    <input type="checkbox" bind:checked={withHooks} />
    <span>Install Claude Stop hook (.claude/settings.local.json)</span>
  </label>
{/if}
<p class="mcp-hint">MCP server: <code class="mono">gitgud-cli mcp</code></p>

<style>
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .lbl {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }
  .mcp-hint {
    margin: 8px 0 0;
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
