<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { PartialDownloads } from "$lib/lfs/downloads.svelte";
  import { FILTER_LABEL, freeing, matchesFilter, sceneChips, shelf, type Filter } from "$lib/lfs/partial";
  import { getRepoProgress } from "$lib/repo/activity";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import { formatBytes } from "$lib/text";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import LfsPackCard from "./LfsPackCard.svelte";
  import LfsPackTree from "./LfsPackTree.svelte";
  import LfsScenesBar from "./LfsScenesBar.svelte";
  import LfsSummary from "./LfsSummary.svelte";

  let {
    repoId,
    repoName,
    oncancel,
  }: {
    repoId: number;
    repoName: string;
    oncancel: () => void;
  } = $props();

  const lfs = new PartialDownloads(untrack(() => repoId), getRepoProgress());
  const plan = $derived(lfs.plan);
  const { partial, working, cancelling, error, progress, locked } = $derived(lfs);

  let filter = $state<Filter>("all");
  let query = $state("");
  /** The opened card, by pack path. */
  let opened = $state<string | null>(null);
  let details = $state(false);

  const cards = $derived(plan ? shelf(plan, filter, query) : []);
  const counts = $derived(
    (Object.keys(FILTER_LABEL) as Filter[]).map((f) => [f, plan?.packs.filter((p) => matchesFilter(p, f)).length ?? 0] as const),
  );
  const chips = $derived(plan ? sceneChips(plan) : { chips: [], offers: [] });
  const sceneChoices = $derived(plan ? plan.allScenes.filter((s) => !plan!.scenes.some((x) => x.path === s)) : []);
  const giveBack = $derived(plan ? freeing(plan) : []);
  /** Files still in the cloud: a picture is drawn only from what is on disk. */
  const inCloud = $derived(new Set(plan?.files.filter((f) => !f.onDisk).map((f) => f.path)));
  const openIndex = $derived(plan && opened ? plan.packs.findIndex((p) => p.path === opened) : -1);
  const openPackFiles = $derived(openIndex >= 0 && plan ? plan.files.filter((f) => f.pack === openIndex) : []);

  const pictures = new AbortController();
  onDestroy(() => {
    lfs.stop();
    pictures.abort();
  });

  function close() {
    lfs.saveSeen();
    oncancel();
  }
</script>

<Dialog title="LFS downloads · {repoName}" width={940} oncancel={close}>
  {#snippet heading()}
    LFS downloads <span class="mu">· {repoName}</span>
    {#if partial}<span class="chip">partial</span>{/if}
  {/snippet}
  {#if !plan || !lfs.draft}
    {#if error}
      <p class="err" role="alert">{error}</p>
    {:else}
      <LoadingBar label="Reading the scenes and what they use…" />
    {/if}
  {:else}
    <div class="lfs">
      <LfsSummary
        {plan}
        planning={lfs.planning}
        working={!!working}
        {partial}
        ondownload={() => lfs.downloadScenes()}
        onmakepartial={() => lfs.makePartial()}
      />

      <LfsScenesBar
        {plan}
        {chips}
        {sceneChoices}
        onswitch={(scene, on) => lfs.switchScene(scene, on)}
        onremove={(path) => lfs.removeScene(path)}
        onadd={(path) => lfs.switchScene({ path, build: false }, true)}
      />

      <div class="filter">
        <input class="find" type="search" placeholder="Find a pack, prop or file…" aria-label="Find a pack, prop or file" bind:value={query} />
        {#each counts as [f, n] (f)}
          <button type="button" class="chip sm" class:on={filter === f} aria-pressed={filter === f} onclick={() => (filter = f)}>{FILTER_LABEL[f]} {n}</button>
        {/each}
        <span class="sp"></span>
        <span class="mu">by size</span>
      </div>

      <div class="shelf">
        <div class="cards">
          {#each cards as i (plan.packs[i].path)}
            {@const pack = plan.packs[i]}
            {@const packBusy = working?.pack === pack.path}
            <LfsPackCard
              {repoId}
              {pack}
              {inCloud}
              signal={pictures.signal}
              workingLabel={packBusy ? (working?.label ?? null) : null}
              progress={packBusy ? progress : null}
              disabled={locked}
              {cancelling}
              onopen={() => (opened = pack.path)}
              onlevel={(level) => lfs.setLevel(pack, level)}
              oncancel={() => lfs.cancel()}
            />
          {:else}
            <p class="mu">No pack matches.</p>
          {/each}
        </div>

        {#if openIndex >= 0}
          {@const pack = plan.packs[openIndex]}
          <LfsPackTree
            {pack}
            {partial}
            files={openPackFiles}
            disabled={locked}
            {cancelling}
            workingHere={working?.pack === pack.path}
            onclose={() => (opened = null)}
            onlevel={(level) => lfs.setLevel(pack, level)}
            oncancel={() => lfs.cancel()}
            onkeep={(path) => lfs.keep(path, opened)}
          />
        {/if}
      </div>

      {#if working && locked}
        <p class="status" role="status">
          <LoadingBar
            label={progress ? taskText(working.label.replace(/…$/, ""), progress) : working.label}
            value={taskFraction(progress)}
          />
          <button type="button" class="sm" disabled={cancelling} onclick={() => lfs.cancel()}>{cancelling ? "Cancelling…" : "Cancel"}</button>
        </p>
      {/if}
      {#if error}
        <p class="err" role="alert">{error}</p>
      {/if}
      {#if details}
        <div class="details">
          <p class="mu">
            {plan.total.files.toLocaleString()} LFS files · {plan.onDisk.files.toLocaleString()} on this PC · {plan.parts.cloud.files.toLocaleString()} in the cloud.
            Saved as <code>lfs.fetchinclude</code> in .git/gitgud/lfs-include.config, included from .git/config: Sourcetree and the terminal follow it.
          </p>
          {#if partial}
            <button type="button" class="sm" disabled={!!working} onclick={() => lfs.downloadAll()}>Download everything and stop choosing</button>
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  {#snippet footer()}
    {#if plan && partial && plan.freeable.bytes > 0}
      <span class="free">
        <b>Free {formatBytes(plan.freeable.bytes)}</b>
        <span class="mu">· {giveBack.slice(0, 3).map((g) => `${g.name} ${formatBytes(g.bytes)}`).join(", ")}{giveBack.length > 3 ? ", …" : ""}</span>
        {#if plan.unityOpen}<span class="warn">Unity has {repoName} open: close it to free space. Downloads still work.</span>{/if}
      </span>
    {:else}
      <span class="mu foot">Sizes in GB = GiB.</span>
    {/if}
    <span class="sp"></span>
    <button type="button" class="sm ghost" aria-expanded={details} onclick={() => (details = !details)}>Details</button>
    <button type="button" onclick={close}>Close</button>
    {#if plan && partial && plan.freeable.bytes > 0}
      <button type="button" class="pri" disabled={!!working || plan.unityOpen} onclick={() => lfs.free()}>Free {formatBytes(plan.freeable.bytes)}</button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .lfs {
    --lfs-scenes: var(--l0);
    --lfs-always: var(--l2);
    --lfs-kept: var(--l4);
    --lfs-shapes: var(--l3);
    --lfs-cloud: color-mix(in srgb, var(--muted) 25%, var(--panel));
    display: grid;
    gap: 12px;
    min-width: 0;
  }
  .mu {
    color: var(--muted);
  }
  .filter {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .find {
    flex: 1;
    max-width: 260px;
    min-width: 140px;
  }
  .shelf {
    position: relative;
    max-height: min(46vh, 520px, 88vh - 402px);
    min-height: 200px;
    overflow: auto;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(270px, 1fr));
    gap: 10px;
  }
  .warn {
    color: var(--warn-ink);
    font-size: 11.5px;
  }
  .free {
    display: grid;
    font-size: 12px;
    min-width: 0;
  }
  .status,
  .err {
    margin: 0;
    font-size: 12px;
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .err {
    color: var(--bad-ink);
  }
  .details p {
    margin: 0 0 6px;
    font-size: 11.5px;
  }
  .foot {
    font-size: 11px;
  }
</style>
