<script lang="ts">
  let { paths, max = 8 }: { paths: string[]; max?: number } = $props();

  const split = (path: string) => {
    const cut = path.lastIndexOf("/") + 1;
    return [path.slice(0, cut), path.slice(cut)];
  };
</script>

<ul>
  {#each paths.slice(0, max) as path (path)}
    {@const [dir, name] = split(path)}
    <li title={path}><span class="dir">{dir}</span><span class="name">{name}</span></li>
  {/each}
  {#if paths.length > max}<li class="ab">and {paths.length - max} more</li>{/if}
</ul>

<style>
  ul {
    margin: 0 0 6px;
    padding: 0;
    list-style: none;
    font: 11.5px/1.6 var(--mono);
  }
  li {
    display: flex;
    min-width: 0;
  }
  .dir {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.65;
  }
  .name {
    flex: none;
    white-space: nowrap;
  }
</style>
