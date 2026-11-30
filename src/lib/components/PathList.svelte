<script lang="ts">
  let { paths, max = 8 }: { paths: string[]; max?: number } = $props();
</script>

<ul>
  {#each paths.slice(0, max) as path (path)}<li>{path}</li>{/each}
  {#if paths.length > max}<li class="ab">and {paths.length - max} more</li>{/if}
</ul>

<style>
  ul {
    margin: 0 0 6px;
    padding-left: 18px;
    font: 11.5px/1.6 var(--mono);
  }
</style>
