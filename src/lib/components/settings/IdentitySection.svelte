<script lang="ts">
  import { onMount } from "svelte";
  import { configGetIdentity, configSetIdentity } from "$lib/api";
  import { Action } from "./action.svelte";

  let {
    activeRepoId,
    activeRepoName,
    onerror,
  }: {
    activeRepoId: number | null;
    activeRepoName: string | null;
    onerror: (message: string | null) => void;
  } = $props();

  let scope = $state<"global" | "local">("global");
  let userName = $state("");
  let userEmail = $state("");
  let savedMsg = $state<string | null>(null);
  const save = new Action((m) => onerror(m));

  async function load(nextScope: "global" | "local") {
    scope = nextScope;
    savedMsg = null;
    onerror(null);
    try {
      const cfg = await configGetIdentity(nextScope === "local" ? activeRepoId : null);
      // Toggled again meanwhile: these are the other scope's, and Save would write them there.
      if (scope === nextScope) {
        userName = cfg.userName ?? "";
        userEmail = cfg.userEmail ?? "";
      }
    } catch (err) {
      if (scope === nextScope) {
        onerror(String(err));
      }
    }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    savedMsg = null;
    save.run(async () => {
      await configSetIdentity(scope === "local" ? activeRepoId : null, userName, userEmail);
      savedMsg = scope === "local" ? `Saved for ${activeRepoName ?? "this repository"}` : "Saved global identity";
    });
  }

  onMount(() => {
    load("global");
  });
</script>

<div class="sec-h">
  <h3>Git Identity</h3>
  <div class="seg" role="group" aria-label="Identity scope">
    <button type="button" class="segb" class:on={scope === "global"} aria-pressed={scope === "global"} onclick={() => load("global")}
      >Global</button
    >
    <button
      type="button"
      class="segb"
      class:on={scope === "local"}
      aria-pressed={scope === "local"}
      disabled={activeRepoId === null}
      onclick={() => load("local")}>{activeRepoName ?? "Current repo"}</button
    >
  </div>
</div>
<form class="idform" onsubmit={submit}>
  <label>
    <span>user.name</span>
    <input type="text" bind:value={userName} placeholder="Your Name" />
  </label>
  <label>
    <span>user.email</span>
    <input type="email" bind:value={userEmail} placeholder="you@example.com" />
  </label>
  <div class="idact">
    <button type="submit" class="pri" disabled={save.running}>{save.running ? "Saving…" : "Save identity"}</button>
    {#if savedMsg}<span class="ok">{savedMsg}</span>{/if}
  </div>
</form>

<style>
  .sec-h {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .sec-h h3 {
    margin: 0;
  }
  .idact {
    display: flex;
    align-items: center;
    gap: 10px;
  }
</style>
