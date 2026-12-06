<script lang="ts" module>
  /** A folder name being typed: a new folder under `parentId`, or a rename of `id`. */
  export type FolderDraft = { kind: "create"; parentId: string | null; value: string } | { kind: "rename"; id: string; value: string };

  export type DragItem = { kind: "repo" | "folder"; id: string };
</script>

<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import type { LibrarySnapshot } from "$lib/api";
  import type { IconName } from "$lib/icons";
  import Icon from "$lib/components/Icon.svelte";
  import LockIcon from "$lib/components/LockIcon.svelte";
  import UnityIcon from "$lib/components/UnityIcon.svelte";
  import { buildFolderTree, smartCounts, type LibrarySelection, type SmartFilter } from "$lib/library/filter";

  let {
    library,
    selection = $bindable(),
    draft = $bindable(),
    dragItem = $bindable(),
    el = $bindable(),
    oncommitdraft,
    ondrop,
    ondeletefolder,
    onfoldermenu,
  }: {
    library: LibrarySnapshot;
    selection: LibrarySelection;
    draft: FolderDraft | null;
    dragItem: DragItem | null;
    el?: HTMLElement | null;
    oncommitdraft: () => void;
    /** `dragItem` dropped on folder `folderId` (`null`: the top level). */
    ondrop: (folderId: string | null) => void;
    ondeletefolder: (folderId: string) => void;
    onfoldermenu: (event: MouseEvent, folderId: string, folderName: string) => void;
  } = $props();

  const collapsed = new SvelteSet<string>();
  let dropTarget = $state<string | null>(null);

  // A repo row's drag ends outside this pane: its last hover mark goes with it.
  $effect(() => {
    if (!dragItem) {
      dropTarget = null;
    }
  });

  const counts = $derived(smartCounts(library.repos));
  const folderNodes = $derived(buildFolderTree(library.folders, library.repos, collapsed));

  const TOP_ITEMS: { id: SmartFilter; label: string; icon: IconName }[] = [
    { id: "all", label: "All repositories", icon: "list" },
    { id: "recent", label: "Recent", icon: "clock" },
    { id: "pinned", label: "Pinned", icon: "star" },
  ];

  const SMART_ITEMS: { id: SmartFilter; label: string; icon?: IconName }[] = [
    { id: "uncommitted", label: "Uncommitted", icon: "dot" },
    { id: "notPushed", label: "Not pushed", icon: "kUp" },
    { id: "locks", label: "Locks I hold" },
    { id: "unity", label: "Unity projects" },
    { id: "missing", label: "Missing on disk", icon: "warning" },
  ];

  const isSmart = (id: SmartFilter) => selection.kind === "smart" && selection.filter === id;

  function toggle(id: string) {
    if (collapsed.has(id)) {
      collapsed.delete(id);
    } else {
      collapsed.add(id);
    }
  }

  function drop(folderId: string | null) {
    dropTarget = null;
    ondrop(folderId);
  }

  /** A drag dropped outside any folder, or cancelled with Esc, must not leave its item armed. */
  function endDrag() {
    dragItem = null;
    dropTarget = null;
  }
  function focusDraftInput(el: HTMLInputElement) {
    queueMicrotask(() => {
      el.focus();
      if (draft?.kind === "rename") {
        el.select();
      }
    });
  }
</script>

{#snippet draftInput(label: string, indent: number)}
  {#if draft}
    <div class="inlineedit" style:padding-left={indent ? `${indent}px` : undefined}>
      <input
        use:focusDraftInput
        type="text"
        aria-label={label}
        bind:value={draft.value}
        onkeydown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.stopPropagation();
            oncommitdraft();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            draft = null;
          }
        }}
        onblur={oncommitdraft}
      />
    </div>
  {/if}
{/snippet}

<nav class="side" bind:this={el} aria-label="Library navigation">
  <section class="sec">
    {#each TOP_ITEMS as item (item.id)}
      <button type="button" class="it" class:sel={isSmart(item.id)} onclick={() => (selection = { kind: "smart", filter: item.id })}>
        <span class="ic"><Icon name={item.icon} /></span>{item.label}<span class="r">{item.id === "all" ? counts.all : counts[item.id] || ""}</span>
      </button>
    {/each}
  </section>

  <section
    class="sec"
    aria-label="Folders"
    ondragover={(e) => {
      if (dragItem) {
        e.preventDefault();
        dropTarget = "__root__";
      }
    }}
    ondrop={(e) => {
      if (e.target === e.currentTarget) {
        drop(null);
      }
    }}
  >
    <h3>
      Folders
      <button type="button" class="bare add" onclick={() => (draft = { kind: "create", parentId: null, value: "" })}>+ new</button>
    </h3>
    {#if draft?.kind === "create" && draft.parentId === null}
      {@render draftInput("New folder name", 0)}
    {/if}
    {#each folderNodes as node (node.folder.id)}
      {@const f = node.folder}
      {@const hasKids = library.folders.some((c) => c.parentId === f.id)}
      {#if draft?.kind === "rename" && draft.id === f.id}
        {@render draftInput("Rename folder", 10 + node.depth * 14)}
      {:else}
        <button
          type="button"
          class="it"
          class:sel={selection.kind === "folder" && selection.folderId === f.id}
          class:drop={dropTarget === f.id}
          style:padding-left="{10 + node.depth * 14}px"
          draggable="true"
          ondragstart={() => (dragItem = { kind: "folder", id: f.id })}
          ondragend={endDrag}
          ondragover={(e) => {
            if (dragItem) {
              e.preventDefault();
              dropTarget = f.id;
            }
          }}
          ondragleave={() => dropTarget === f.id && (dropTarget = null)}
          ondrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            drop(f.id);
          }}
          onclick={() => (selection = { kind: "folder", folderId: f.id })}
          ondblclick={() => hasKids && toggle(f.id)}
          onkeydown={(e) => {
            if (e.key === "F2") {
              e.preventDefault();
              draft = { kind: "rename", id: f.id, value: f.name };
            } else if (e.key === "Delete") {
              e.preventDefault();
              ondeletefolder(f.id);
            }
          }}
          oncontextmenu={(e) => onfoldermenu(e, f.id, f.name)}
        >
          <span
            class="ic"
            role="presentation"
            onclick={(e) => {
              if (hasKids) {
                e.stopPropagation();
                toggle(f.id);
              }
            }}
          >
            <Icon name={hasKids && !collapsed.has(f.id) ? "folderOpen" : "folder"} />
          </span>
          <span class="nm">{f.name}</span>
          <span class="r">{node.totalCount || ""}</span>
        </button>
      {/if}
      {#if draft?.kind === "create" && draft.parentId === f.id}
        {@render draftInput("New subfolder name", 24 + node.depth * 14)}
      {/if}
    {/each}
  </section>

  <section class="sec" aria-label="Smart filters">
    <h3>Smart filters</h3>
    {#each SMART_ITEMS as item (item.id)}
      <button type="button" class="it" class:sel={isSmart(item.id)} onclick={() => (selection = { kind: "smart", filter: item.id })}>
        <span class="ic">{#if item.id === "unity"}<UnityIcon size={10} />{:else if item.id === "locks"}<LockIcon size={10} />{:else if item.icon}<Icon name={item.icon} />{/if}</span>{item.label}<span class="r">{counts[item.id] || ""}</span>
      </button>
    {/each}
  </section>
</nav>

<style>
  .side {
    background: var(--panel);
    overflow-y: auto;
    padding: 6px 0;
    display: grid;
    align-content: start;
    gap: 8px;
  }
  .sec {
    display: grid;
  }
  h3 {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin: 0;
    padding: 4px 10px;
    font: 600 10.5px var(--mono);
    text-transform: uppercase;
    color: var(--muted);
  }
  .add {
    font: 500 11px var(--body);
    text-transform: none;
    color: var(--l0);
    padding: 0 4px;
    border-radius: 3px;
  }
  .add:hover {
    background: var(--hover);
  }
  .it {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--row-h-sm, 22px);
    padding: 2px 10px;
    border: 0;
    background: transparent;
    color: var(--fg);
    text-align: left;
    font-size: 12px;
  }
  .it:hover {
    background: var(--hover);
  }
  .it.sel {
    background: var(--sel);
    font-weight: 600;
  }
  .it.drop {
    outline: 2px dashed var(--l0);
    outline-offset: -2px;
  }
  .it .ic {
    width: 14px;
    text-align: center;
    color: var(--muted);
    flex: none;
  }
  .it .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .it .r {
    margin-left: auto;
    color: var(--muted);
    font: 11px var(--mono);
  }
  .inlineedit {
    padding: 2px 8px;
  }
  .inlineedit input {
    width: 100%;
    font: inherit;
    padding: 3px 6px;
    border: 1px solid var(--l0);
    border-radius: 4px;
    background: var(--bg);
    color: var(--fg);
  }
</style>
