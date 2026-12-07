<script lang="ts">
  let { items, side = false }: { items: (string | [string, string])[]; side?: boolean } = $props();
</script>

<div class="files" class:side>
  <div class="fh">{items.length} changes</div>
  <ul>
    {#each items as item, i (i)}
      <li class:one={typeof item === "string"}>
        <i>+</i>
        {#if typeof item === "string"}
          <b>{item}</b>
        {:else}
          <b>{item[0]}</b><span>{item[1]}</span>
        {/if}
      </li>
    {/each}
  </ul>
</div>

<style>
  .files {
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
    margin-bottom: 18px;
  }

  .fh {
    padding: 6px 12px;
    font: 600 11px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }

  li {
    display: grid;
    grid-template-columns: 18px 170px 1fr;
    gap: 10px;
    padding: 9px 12px;
    border-top: 1px solid var(--line);
    font-size: 14px;
    align-items: baseline;
  }

  li:first-child {
    border-top: 0;
  }

  li.one {
    grid-template-columns: 18px 1fr;
  }

  i {
    font: 700 12px var(--mono);
    font-style: normal;
    color: var(--l2);
  }

  .side i {
    color: var(--l1);
  }

  b {
    font-weight: 600;
  }

  span {
    color: var(--muted);
  }

  @media (max-width: 599px) {
    li {
      grid-template-columns: 18px 1fr;
    }

    span {
      grid-column: 2;
    }
  }
</style>
