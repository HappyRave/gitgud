<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
</script>

<!-- The strip's way into the drawer while nothing runs; the job indicator takes its place otherwise. -->
<button
  type="button"
  class="jobs-btn"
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
    all: unset;
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    margin-left: -6px;
    margin-right: -8px;
    border-radius: 4px;
    color: var(--muted);
    cursor: pointer;
  }
  .jobs-btn:hover,
  .jobs-btn.on {
    background: var(--hover);
    color: var(--fg);
  }
</style>
