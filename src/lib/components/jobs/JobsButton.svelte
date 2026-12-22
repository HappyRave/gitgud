<script lang="ts">
  import Icon from "$lib/components/chrome/Icon.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
</script>

<!-- The strip's way into the drawer while nothing runs; the job indicator takes its place otherwise. -->
<button
  type="button"
  class="jobs-btn ghost icon xs"
  class:on={jobCenter.open}
  title="Jobs (Ctrl+J)"
  aria-label="Jobs"
  aria-expanded={jobCenter.open}
  onclick={() => jobCenter.toggle()}
>
  <Icon name="list" />
</button>

<style>
  .jobs-btn {
    margin-left: -6px;
    margin-right: -8px;
  }
</style>
