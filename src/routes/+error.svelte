<script lang="ts">
  import { page } from "$app/state";
  import CrashPage from "$lib/components/chrome/CrashPage.svelte";
</script>

<CrashPage error={page.error} />
