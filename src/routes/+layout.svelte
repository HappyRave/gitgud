<script lang="ts">
  import CrashPage from "$lib/components/chrome/CrashPage.svelte";

  let { children } = $props();
</script>

<svelte:boundary onerror={(err) => console.error("gitgud broke:", err)}>
  {@render children()}
  {#snippet failed(error)}
    <CrashPage {error} />
  {/snippet}
</svelte:boundary>
