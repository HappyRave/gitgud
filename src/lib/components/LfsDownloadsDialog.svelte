<script lang="ts">
  import { onDestroy } from "svelte";
  import { failure } from "$lib/failure";
  import { listenWhileMounted } from "$lib/listen";
  import {
    cancelTask,
    lfsPartialApply,
    lfsPartialPlan,
    lfsPartialSaveSeen,
    lfsPartialUpdate,
    onTaskProgress,
    type Level,
    type LfsPlan,
    type Pack,
    type PartialState,
    type Progress,
    type SceneShare,
  } from "$lib/api";
  import { formatBytes } from "$lib/text";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import { getRepoProgress } from "$lib/repo/activity";
  import LoadingBar from "./LoadingBar.svelte";
  import {
    FILTER_LABEL,
    freeing,
    matchesFilter,
    packName,
    raises,
    sceneChips,
    shelf,
    stem,
    withKept,
    withLevel,
    withScene,
    withSeen,
    withoutScene,
    type Filter,
  } from "$lib/lfs/partial";
  import Dialog from "./Dialog.svelte";
  import LfsPackCard from "./lfs/LfsPackCard.svelte";
  import LfsPackTree from "./lfs/LfsPackTree.svelte";
  import LfsScenesBar from "./lfs/LfsScenesBar.svelte";
  import LfsSummary from "./lfs/LfsSummary.svelte";

  let {
    repoId,
    repoName,
    oncancel,
  }: {
    repoId: number;
    repoName: string;
    oncancel: () => void;
  } = $props();

  // Raw: every LFS file of the repo, replaced whole, never edited in place.
  let plan = $state.raw<LfsPlan | null>(null);
  /** The state as chosen; ahead of `plan` while a download or a preview is on its way. */
  let draft = $state<PartialState | null>(null);
  let planning = $state(true);
  /** The download under way, and the pack it's for (null: the whole dialog's). */
  let working = $state<{ label: string; pack: string | null } | null>(null);
  let progress = $state<Progress | null>(null);
  let cancelling = $state(false);
  let error = $state<string | null>(null);
  let filter = $state<Filter>("all");
  let query = $state("");
  /** The opened card, by pack path. */
  let opened = $state<string | null>(null);
  let details = $state(false);
  /** A change made while a download runs: sent when it ends. */
  let queued: { label: string; pack: string | null } | null = null;
  let seq = 0;
  let mounted = true;
  const repoProgress = getRepoProgress();

  const partial = $derived(!!plan?.partial);
  const cards = $derived(plan ? shelf(plan, filter, query) : []);
  const counts = $derived(
    plan
      ? (Object.keys(FILTER_LABEL) as Filter[]).map((f) => [f, plan!.packs.filter((p) => matchesFilter(p, f)).length] as const)
      : [],
  );
  const chips = $derived(plan ? sceneChips(plan) : { chips: [], offers: [] });
  const sceneChoices = $derived(plan ? plan.allScenes.filter((s) => !plan!.scenes.some((x) => x.path === s)) : []);
  const giveBack = $derived(plan ? freeing(plan) : []);
  /** Files still in the cloud: a picture is drawn only from what is on disk. */
  const inCloud = $derived(new Set(plan ? plan.files.filter((f) => !f.onDisk).map((f) => f.path) : []));
  const pictures = new AbortController();
  const openIndex = $derived(plan && opened ? plan.packs.findIndex((p) => p.path === opened) : -1);
  const openPackFiles = $derived(openIndex >= 0 && plan ? plan.files.filter((f) => f.pack === openIndex) : []);

  let editTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => {
    mounted = false;
    pictures.abort();
    clearTimeout(editTimer);
  });

  function replan(state: PartialState | null) {
    const mine = ++seq;
    planning = true;
    error = null;
    repoProgress.activity("Planning LFS downloads…", () => lfsPartialPlan(repoId, state)).then(
      (p) => {
        if (mine !== seq || !mounted || working) {
          return;
        }
        plan = p;
        draft ??= p.state;
        planning = false;
      },
      (e) => {
        if (mine === seq && mounted && !working) {
          error = String(e);
          planning = false;
        }
      },
    );
  }
  replan(null);

  listenWhileMounted(
    onTaskProgress((id, op, p) => {
      if (id === repoId && op === "lfs" && working) {
        progress = p;
      }
    }),
  );

  /** A partial repo gets a change at once (downloading what it adds); a whole one previews it. */
  function choose(next: PartialState, label: string, pack: string | null = null) {
    if (working && working.pack === null) {
      return;
    }
    draft = next;
    if (!partial) {
      planning = true;
      clearTimeout(editTimer);
      editTimer = setTimeout(() => replan(next), 250);
      return;
    }
    if (working) {
      queued = { label, pack };
      return;
    }
    void send(label, pack);
  }

  function cancelDownload() {
    if (cancelling) {
      return;
    }
    cancelling = true;
    cancelTask(repoId).catch((e) => {
      if (mounted) {
        cancelling = false;
        error = String(e);
      }
    });
  }

  async function withBusy(label: string, pack: string | null, task: (mine: number) => Promise<void>): Promise<number> {
    const mine = ++seq;
    working = { label, pack };
    progress = null;
    cancelling = false;
    error = null;
    try {
      await task(mine);
    } catch (e) {
      if (mounted && mine === seq) {
        const { kind, message } = failure(e);
        error = kind === "cancelled" ? null : message;
      }
    } finally {
      if (mounted && mine === seq) {
        working = null;
        cancelling = false;
        planning = false;
      }
    }
    return mine;
  }

  async function send(label: string, pack: string | null) {
    let sent = false;
    const mine = await withBusy(label, pack, async (idMine) => {
      const nextDraft = draft;
      const followed = repoProgress.runLfs
        ? await repoProgress.runLfs(async (id) => ({
            value: await lfsPartialUpdate(id, nextDraft, null),
            notice: null,
          }))
        : await lfsPartialUpdate(repoId, nextDraft, null);
      sent = true;
      if (mounted && idMine === seq && followed.plan) {
        plan = followed.plan;
      }
    });
    if (!mounted || mine !== seq) {
      return;
    }
    const next = queued;
    queued = null;
    if (next) {
      await send(next.label, next.pack);
    } else if (!sent) {
      await showSaved(mine);
    }
  }

  /** The choice was saved before its download stopped: show it, so it can be taken back. */
  async function showSaved(mine: number) {
    try {
      const saved = await lfsPartialPlan(repoId, null);
      if (mounted && mine === seq && !working) {
        plan = saved;
        draft = saved.state;
      }
    } catch (e) {
      if (mounted && mine === seq) {
        error ??= String(e);
      }
    }
  }

  async function run(label: string, job: (id: number) => Promise<LfsPlan>) {
    if (working && working.pack === null) {
      return;
    }
    queued = null;
    clearTimeout(editTimer);
    await withBusy(label, null, async (idMine) => {
      const nextPlan = repoProgress.runLfs
        ? await repoProgress.runLfs(async (id) => ({ value: await job(id), notice: null }))
        : await job(repoId);
      if (mounted && idMine === seq) {
        plan = nextPlan;
        draft = nextPlan.state;
      }
    });
  }

  function setLevel(pack: Pack, level: Level) {
    if (!draft || pack.level === level) {
      return;
    }
    const verb = raises(pack.level, level) ? "Downloading" : "Saving";
    choose(withLevel(draft, pack.path, level), `${verb} ${packName(pack)}…`, pack.path);
  }

  const switchScene = (s: SceneShare, on: boolean) =>
    draft && choose(withScene(draft, s.path, on, s.build), on ? `Downloading what ${stem(s.path)} uses…` : "Saving…");
  const removeScene = (path: string) => draft && choose(withoutScene(draft, path), "Saving…");
  const addScene = (path: string) => draft && choose(withScene(draft, path, true), `Downloading what ${stem(path)} uses…`);
  const keep = (path: string) => draft && choose(withKept(draft, path), `Downloading ${path}…`, opened);
  const free = () => draft && run("Freeing space…", (id) => lfsPartialApply(id, draft));
  const makePartial = () => draft && run("Keeping only what you use…", (id) => lfsPartialApply(id, draft));
  const whole = () => run("Downloading every LFS file…", (id) => lfsPartialApply(id, null));

  function close() {
    // Packs shown now are no longer new next time.
    if (plan?.partial && draft) {
      const seen = withSeen(draft, plan);
      if (seen !== draft) {
        lfsPartialSaveSeen(repoId, seen.seen).catch((e) => console.error("LFS downloads: saving seen packs:", e));
      }
    }
    oncancel();
  }
</script>

<Dialog title="LFS downloads · {repoName}" width={940} oncancel={close}>
  {#snippet heading()}
    LFS downloads <span class="mu">· {repoName}</span>
    {#if partial}<span class="chip">partial</span>{/if}
  {/snippet}
  {#if !plan || !draft}
    {#if error}
      <p class="err" role="alert">{error}</p>
    {:else}
      <LoadingBar label="Reading the scenes and what they use…" />
    {/if}
  {:else}
    <div class="lfs">
      <LfsSummary
        {plan}
        {planning}
        working={!!working}
        {partial}
        ondownload={() => choose(draft!, "Downloading what your scenes use…")}
        onmakepartial={makePartial}
      />

      <LfsScenesBar {plan} {chips} {sceneChoices} onswitch={switchScene} onremove={removeScene} onadd={addScene} />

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
              index={i}
              {plan}
              {inCloud}
              signal={pictures.signal}
              workingLabel={packBusy ? (working?.label ?? null) : null}
              progress={packBusy ? progress : null}
              disabled={!draft || working?.pack === null}
              {cancelling}
              onopen={() => (opened = pack.path)}
              onlevel={(level) => setLevel(pack, level)}
              oncancel={cancelDownload}
            />
          {:else}
            <p class="mu">No pack matches.</p>
          {/each}
        </div>

        {#if openIndex >= 0}
          {@const pack = plan.packs[openIndex]}
          <LfsPackTree
            {pack}
            index={openIndex}
            {plan}
            files={openPackFiles}
            disabled={!draft || working?.pack === null}
            {cancelling}
            workingHere={working?.pack === pack.path}
            onclose={() => (opened = null)}
            onlevel={(level) => setLevel(pack, level)}
            oncancel={cancelDownload}
            onkeep={keep}
          />
        {/if}
      </div>

      {#if working && !working.pack}
        <p class="status" role="status">
          <LoadingBar
            label={progress ? taskText(working.label.replace(/…$/, ""), progress) : working.label}
            value={taskFraction(progress)}
          />
          <button type="button" class="sm" disabled={cancelling} onclick={cancelDownload}>{cancelling ? "Cancelling…" : "Cancel"}</button>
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
            <button type="button" class="sm" disabled={!!working} onclick={whole}>Download everything and stop choosing</button>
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
      <button type="button" class="pri" disabled={!!working || plan.unityOpen} onclick={free}>Free {formatBytes(plan.freeable.bytes)}</button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .lfs {
    --lfs-scenes: var(--l0);
    --lfs-always: var(--l2);
    --lfs-kept: var(--l4);
    --lfs-shapes: var(--l3);
    --lfs-cloud: var(--hover);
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
    max-height: min(46vh, 520px);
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
