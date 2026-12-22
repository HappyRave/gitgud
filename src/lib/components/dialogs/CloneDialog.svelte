<script lang="ts">
  import { onMount } from "svelte";
  import { pickFolder } from "$lib/api";
  import { cloneTask, type CloneRequest } from "$lib/library/clone.svelte";
  import { cloneUrlFrom } from "$lib/library/cloneUrl";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import RemoteRepoList from "$lib/components/library/RemoteRepoList.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import SuggestInput from "$lib/components/chrome/SuggestInput.svelte";

  let {
    initialFolderPath = "",
    folders = [],
    error = null,
    onstart,
    oncancel,
  }: {
    initialFolderPath?: string;
    /** Existing Library folder labels, offered as the field's suggestions. */
    folders?: string[];
    /** Why the last clone failed. */
    error?: string | null;
    onstart: (request: CloneRequest) => void;
    /** Closes the dialog; a running clone carries on. */
    oncancel: () => void;
  } = $props();

  const running = cloneTask.running;
  let url = $state(running?.url ?? "");
  let dest = $state(running?.dest ?? "");
  let destEdited = $state(false);
  /** The folder Browse… picked, while the field still holds what it gave. */
  let picked = $state<string | null>(null);
  /** The picked folder is the repo's root, rather than the parent of a folder named after the repo. */
  let intoPicked = $state(true);
  let folderPath = $state(running?.folderPath ?? "");
  let longPaths = $state(running?.longPaths ?? true);
  /** R10-B: pointers first, then what the build's scenes use. Repos without Unity scenes still get every file. */
  let lfsPartial = $state(running?.lfsPartial ?? true);
  let urlInput = $state<HTMLInputElement | null>(null);
  let cancelError = $state<string | null>(null);
  const cloning = $derived(cloneTask.running !== null);

  function inferRepoName(raw: string): string {
    const clean = raw.trim().replace(/[\\/]+$/, "").replace(/\.git$/i, "");
    const tail = clean.split(/[/:\\]/).pop() ?? "";
    return tail.trim();
  }

  onMount(() => {
    if (!running) {
      folderPath = initialFolderPath;
    }
    requestAnimationFrame(() => urlInput?.focus());
  });

  function destIn(base: string): string {
    const name = inferRepoName(url);
    const sep = base.includes("\\") ? "\\" : "/";
    return intoPicked || !name ? base : `${base}${sep}${name}`;
  }

  async function pickDestParent() {
    const folder = await pickFolder(intoPicked ? "Choose the folder to clone into" : "Choose parent folder");
    if (!folder) {
      return;
    }
    picked = folder.replace(/[\\/]+$/, "");
    dest = destIn(picked);
    destEdited = true;
  }

  function updateDestFromUrl(typed: string) {
    const nextUrl = cloneUrlFrom(typed);
    url = nextUrl;
    if (picked !== null) {
      dest = destIn(picked);
    } else if (!destEdited && dest) {
      const name = inferRepoName(nextUrl);
      const parent = dest.replace(/[\\/][^\\/]*$/, "");
      if (name && parent) {
        const sep = dest.includes("\\") ? "\\" : "/";
        dest = `${parent}${sep}${name}`;
      }
    }
  }

  const valid = $derived(url.trim().length > 0 && dest.trim().length > 0);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!valid || cloning) {
      return;
    }
    cancelError = null;
    onstart({ url: url.trim(), dest: dest.trim(), folderPath: folderPath.trim() || null, longPaths, lfsPartial });
  }
</script>

<Dialog title="Clone a repository" width={500} {oncancel}>
  <form onsubmit={submit}>
    {#if error || cancelError}
      <p role="alert" class="flag bad">{error ?? cancelError}</p>
    {/if}

    <label class="field">
      <span class="ab">Repository URL</span>
      <input
        bind:this={urlInput}
        type="text"
        value={url}
        disabled={cloning}
        oninput={(e) => {
          const input = e.currentTarget as HTMLInputElement;
          updateDestFromUrl(input.value);
          if (input.value !== url) {
            input.value = url;
          }
        }}
        placeholder="Paste a URL, or type to search your repositories"
        aria-label="Repository URL"
      />
    </label>

    <RemoteRepoList query={url} disabled={cloning} onpick={updateDestFromUrl} />

    <div class="field">
      <span class="ab">Destination folder</span>
      <div class="row">
        <input
          type="text"
          value={dest}
          disabled={cloning}
          oninput={(e) => {
            dest = (e.currentTarget as HTMLInputElement).value;
            destEdited = true;
            picked = null;
          }}
          placeholder="D:\Work\repo"
          aria-label="Destination folder"
        />
        <button type="button" disabled={cloning} onclick={pickDestParent}>Browse…</button>
      </div>
      <label class="chk">
        <input
          type="checkbox"
          bind:checked={intoPicked}
          disabled={cloning}
          onchange={() => {
            if (picked !== null) {
              dest = destIn(picked);
            }
          }}
        />
        <span>Clone into the chosen folder itself, not a subfolder named after the repo</span>
      </label>
    </div>

    <div class="field">
      <span class="ab">Library folder (optional)</span>
      <SuggestInput bind:value={folderPath} suggestions={folders} label="Library folder" placeholder="Studio / VR" disabled={cloning} />
    </div>

    <label class="chk">
      <input type="checkbox" bind:checked={longPaths} disabled={cloning} />
      <span>Enable Windows long paths (<code>core.longpaths</code>)</span>
    </label>

    <label class="chk">
      <input type="checkbox" bind:checked={lfsPartial} disabled={cloning} />
      <span>LFS: download only what the build's scenes use (change it later from Ctrl+K › LFS downloads)</span>
    </label>

    {#if cloning}
      <div class="prog" role="status" aria-label="Clone progress">
        <LoadingBar label={taskText("Cloning", cloneTask.progress)} value={taskFraction(cloneTask.progress)} stacked />
      </div>
    {/if}

    <div class="bt">
      {#if cloning}
        <span class="ab">Closing this keeps it cloning</span>
        <span class="sp"></span>
        <button type="button" onclick={() => cloneTask.cancel().catch((err) => (cancelError = String(err)))}>Cancel clone</button>
        <button type="button" class="pri" onclick={oncancel}><span class="run">Hide <span class="k">Esc</span></span></button>
      {:else}
        <span class="ab">Shows progress, and you can cancel</span>
        <span class="sp"></span>
        <button type="button" onclick={oncancel}>Cancel</button>
        <button type="submit" class="pri" disabled={!valid}><span class="run">Clone <span class="k"><Icon name="kEnter" /></span></span></button>
      {/if}
    </div>
  </form>
</Dialog>

<style>
  form {
    display: grid;
    gap: 10px;
  }
  .row {
    display: flex;
    gap: 6px;
  }
  .row input {
    flex: 1;
  }
  .row button {
    height: 29px;
  }
  .prog {
    display: flex;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
  }
  .bt {
    display: flex;
    gap: 6px;
    align-items: center;
  }
</style>
