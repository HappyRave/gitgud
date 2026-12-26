<script lang="ts">
  import { onMount } from "svelte";
  import { configGetIdentity, configSetIdentity } from "$lib/api";
  import Seg from "$lib/components/chrome/Seg.svelte";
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
  /** The fields hold what `scope` has saved; until then they may be the other scope's. */
  let loaded = $state(false);
  let savedMsg = $state<string | null>(null);
  const save = new Action((m) => onerror(m));

  async function load(nextScope: "global" | "local") {
    scope = nextScope;
    loaded = false;
    savedMsg = null;
    onerror(null);
    try {
      const cfg = await configGetIdentity(nextScope === "local" ? activeRepoId : null);
      // Toggled again meanwhile: these are the other scope's, and Save would write them there.
      if (scope === nextScope) {
        userName = cfg.userName ?? "";
        userEmail = cfg.userEmail ?? "";
        loaded = true;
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
  <Seg
    label="Identity scope"
    size="sm"
    options={[
      { value: "global", label: "Global" },
      { value: "local", label: activeRepoName ?? "Current repo", disabled: activeRepoId === null },
    ]}
    value={scope}
    onpick={load}
  />
</div>
<form onsubmit={submit}>
  <label>
    <span>user.name</span>
    <input type="text" bind:value={userName} placeholder="Your Name" />
  </label>
  <label>
    <span>user.email</span>
    <input type="email" bind:value={userEmail} placeholder="you@example.com" />
  </label>
  <div class="idact">
    <button type="submit" class="pri" disabled={save.running || !loaded}>{save.running ? "Saving…" : "Save identity"}</button>
    {#if savedMsg}<span class="ok">{savedMsg}</span>{/if}
  </div>
</form>

<style>
  form {
    display: grid;
    gap: 8px;
  }
  label {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  .idact {
    display: flex;
    align-items: center;
    gap: 10px;
  }
</style>
