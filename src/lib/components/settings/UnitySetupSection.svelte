<script lang="ts">
  import { unityApplyRepoSetup, type UnityRepoSetupStatus } from "$lib/api";
  import { Action } from "./action.svelte";

  let {
    repoId,
    setup = $bindable(),
    onerror,
  }: {
    repoId: number;
    setup: UnityRepoSetupStatus;
    onerror: (message: string | null) => void;
  } = $props();

  const fixing = new Action((m) => onerror(m));

  function fix() {
    fixing.run(async () => {
      setup = await unityApplyRepoSetup(repoId, setup.gitignoreMissing.length > 0, setup.gitattributesMissing.length > 0);
    });
  }
</script>

<h3>Unity Project Setup</h3>
<dl class="diag">
  <dt>Serialization</dt>
  <dd>
    {setup.forceTextOk ? "Force Text ✓" : `Mode ${setup.serializationMode ?? "unknown"} — set Asset Serialization to Force Text in Unity`}
  </dd>
  <dt>.gitignore</dt>
  <dd>
    {setup.gitignoreMissing.length === 0 ? "Standard Unity ignores present ✓" : `Missing ${setup.gitignoreMissing.join(", ")}`}
  </dd>
  <dt>.gitattributes</dt>
  <dd>
    {setup.gitattributesMissing.length === 0
      ? "Standard Unity rules present ✓"
      : `Missing ${setup.gitattributesMissing.length} standard rule(s)`}
  </dd>
</dl>
{#if setup.gitignoreMissing.length > 0 || setup.gitattributesMissing.length > 0}
  <div class="act">
    <button type="button" class="pri" disabled={fixing.running} onclick={fix}>
      {fixing.running ? "Updating…" : "Fix Unity .gitignore / .gitattributes"}
    </button>
  </div>
{/if}

<style>
  .act {
    margin-top: 8px;
  }
</style>
