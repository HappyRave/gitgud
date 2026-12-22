<script lang="ts">
  import { unityApplyRepoSetup, type UnityRepoSetupStatus } from "$lib/api";
  import Icon from "$lib/components/chrome/Icon.svelte";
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
    {#if setup.forceTextOk}Force Text <Icon name="check" />{:else}Mode {setup.serializationMode ?? "unknown"} — set Asset Serialization to Force
      Text in Unity{/if}
  </dd>
  <dt>.gitignore</dt>
  <dd>
    {#if setup.gitignoreMissing.length === 0}Standard Unity ignores present <Icon name="check" />{:else}Missing {setup.gitignoreMissing.join(
        ", ",
      )}{/if}
  </dd>
  <dt>.gitattributes</dt>
  <dd>
    {#if setup.gitattributesMissing.length === 0}Standard Unity rules present <Icon name="check" />{:else}Missing {setup
        .gitattributesMissing.length} standard rule(s){/if}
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
