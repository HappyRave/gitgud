<script lang="ts">
  import type { Conflict } from "$lib/api";
  import { groupByKind } from "$lib/merge/resolve";
  import { fileName } from "$lib/text";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    conflicts,
    selected,
    onselect,
  }: {
    conflicts: Conflict[];
    selected: string | null;
    onselect: (path: string) => void;
  } = $props();

  const groups = $derived(groupByKind(conflicts));
  const left = $derived(conflicts.filter((c) => !c.resolved).length);

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") {
      return;
    }
    event.preventDefault();
    const order = groups.flatMap((g) => g.conflicts.map((c) => c.path));
    const at = selected ? order.indexOf(selected) : -1;
    const next = order[Math.max(0, Math.min(order.length - 1, at + (event.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      onselect(next);
      const buttons = (event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[data-path]");
      [...buttons].find((b) => b.dataset.path === next)?.focus();
    }
  }
</script>

<nav class="cf" aria-label="Conflicts">
  <div class="ph">Conflicts <span class="ct">· {left ? `${left} of ${conflicts.length} left` : "all resolved"}</span><span class="r"><Icon name="kUpDown" /></span></div>
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <ul onkeydown={onKeydown}>
    {#each groups as group (group.label)}
      <li class="grp">{group.label} <span class="how">· {group.how}</span><span class="r">{group.conflicts.length}</span></li>
      {#each group.conflicts as c (c.path)}
        <li>
          <button
            class="it"
            class:sel={c.path === selected}
            class:done={c.resolved}
            aria-current={c.path === selected ? "true" : undefined}
            data-path={c.path}
            title={c.path}
            onclick={() => onselect(c.path)}
          >
            <span class="st" class:ok={c.resolved}>{#if c.resolved}<Icon name="check" />{:else}U{/if}</span>
            <span class="names"><span class="n cut">{fileName(c.path)}</span><span class="in cut">{c.path.split("/").at(-2)}</span></span>
            {#if c.resolved}
              <span class="r ok">{c.how ?? "resolved"}</span>
            {/if}
          </button>
        </li>
      {/each}
    {/each}
  </ul>
  <p class="foot ab">Resolved files are staged as you go. Ctrl+Z undoes a pick.</p>
</nav>

<style>
  .cf {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--panel);
    border-right: 1px solid var(--line);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    flex: 1;
  }
  .grp {
    border-top-color: transparent;
  }
  .how {
    font: 11.5px var(--body);
    letter-spacing: 0;
    text-transform: none;
  }
  .it {
    gap: 6px;
    height: 24px;
    padding: 0 10px;
    white-space: nowrap;
    overflow: hidden;
  }
  .st {
    font: 600 10.5px var(--mono);
    width: 14px;
    text-align: center;
    flex: none;
    color: var(--bad-ink);
  }
  .st.ok {
    color: var(--add-ink);
  }
  /* One line high: a folder that doesn't fit beside its file wraps out of sight. */
  .names {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    column-gap: 6px;
    height: 24px;
    line-height: 24px;
    overflow: hidden;
  }
  .n,
  .in {
    max-width: 100%;
  }
  .in {
    color: var(--muted);
  }
  .done .n {
    color: var(--muted);
  }
  .r {
    margin-left: auto;
    padding-left: 6px;
    color: var(--muted);
    font: 10.5px var(--mono);
    flex: none;
  }
  .foot {
    margin: 0;
    padding: 10px;
    border-top: 1px solid var(--line);
  }
</style>
