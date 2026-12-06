<script lang="ts">
  import { onDestroy } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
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
    type Part,
    type PartialState,
    type PlanFile,
    type Progress,
    type SceneShare,
  } from "$lib/api";
  import { formatBytes } from "$lib/text";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import { getRepoProgress } from "$lib/repo/activity";
  import LoadingBar from "./LoadingBar.svelte";
  import {
    FILTER_LABEL,
    LEVELS,
    LEVEL_LABEL,
    PARTS,
    PART_ABOUT,
    PART_LABEL,
    childrenOf,
    donut,
    freeing,
    gauge,
    levelHint,
    matchesFilter,
    packName,
    raises,
    sceneChips,
    shelf,
    stem,
    under,
    why,
    withKept,
    withLevel,
    withScene,
    withSeen,
    withoutScene,
    type Filter,
  } from "$lib/lfs/partial";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import ClayPicture from "./ClayPicture.svelte";
  import SuggestInput from "./SuggestInput.svelte";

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
  /** The opened card, by pack path, and its expanded folders. */
  let opened = $state<string | null>(null);
  const folders = new SvelteSet<string>();
  let details = $state(false);
  let adding = $state<string | null>(null);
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
  const drawable = (pack: Pack, slot: number) => {
    const p = pack.prefabs[slot];
    return p && pack.level !== "lean" && !inCloud.has(p) ? p : null;
  };
  const pictures = new AbortController();
  onDestroy(() => {
    mounted = false;
    pictures.abort();
  });
  const openIndex = $derived(plan && opened ? plan.packs.findIndex((p) => p.path === opened) : -1);
  const openPackFiles = $derived(openIndex >= 0 && plan ? plan.files.filter((f) => f.pack === openIndex) : []);
  const FOLDER_STEP = 200;
  let folderLimits = $state<Record<string, number>>({});
  $effect(() => {
    void opened;
    folderLimits = {};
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

  // A whole repo previews: a plan walks the scenes' references, so a few clicks in a row plan once.
  let editTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(editTimer));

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

  async function send(label: string, pack: string | null) {
    const mine = ++seq;
    working = { label, pack };
    progress = null;
    cancelling = false;
    error = null;
    try {
      const nextDraft = draft;
      const followed = repoProgress.runLfs
        ? await repoProgress.runLfs(async (id) => ({
            value: await lfsPartialUpdate(id, nextDraft, null),
            notice: null,
          }))
        : await lfsPartialUpdate(repoId, nextDraft, null);
      if (mounted && mine === seq && followed.plan) {
        plan = followed.plan;
      }
    } catch (e) {
      if (mounted && mine === seq) {
        error = String(e) === "cancelled" ? null : String(e);
      }
    } finally {
      if (mounted && mine === seq) {
        working = null;
        cancelling = false;
        planning = false;
      }
    }
    if (!mounted || mine !== seq) {
      return;
    }
    const next = queued;
    queued = null;
    if (next) {
      await send(next.label, next.pack);
    }
  }

  async function run(label: string, job: (id: number) => Promise<LfsPlan>) {
    if (working && working.pack === null) {
      return;
    }
    const mine = ++seq;
    queued = null;
    clearTimeout(editTimer);
    working = { label, pack: null };
    progress = null;
    cancelling = false;
    error = null;
    try {
      const nextPlan = repoProgress.runLfs
        ? await repoProgress.runLfs(async (id) => ({ value: await job(id), notice: null }))
        : await job(repoId);
      if (mounted && mine === seq) {
        plan = nextPlan;
        draft = nextPlan.state;
      }
    } catch (e) {
      if (mounted && mine === seq) {
        error = String(e) === "cancelled" ? null : String(e);
      }
    } finally {
      if (mounted && mine === seq) {
        working = null;
        cancelling = false;
        planning = false;
      }
    }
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
  const keep = (path: string) => draft && choose(withKept(draft, path), `Downloading ${path}…`, opened);
  const free = () => draft && run("Freeing space…", (id) => lfsPartialApply(id, draft));
  const makePartial = () => draft && run("Keeping only what you use…", (id) => lfsPartialApply(id, draft));
  const whole = () => run("Downloading every LFS file…", (id) => lfsPartialApply(id, null));

  function addScene(event: SubmitEvent) {
    event.preventDefault();
    const path = adding?.trim();
    if (draft && path) {
      choose(withScene(draft, path, true), `Downloading what ${stem(path)} uses…`);
    }
    adding = null;
  }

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

  const share = (bytes: number) => formatBytes(bytes);
</script>

{#snippet bar(parts: Record<Part, { bytes: number }>, total: number, freeable: number, thin = false)}
  <div class="g" class:thin>
    {#each gauge(parts, total, freeable) as piece (piece.part)}
      <i class={piece.part} style:width="{piece.pct}%"></i>
    {/each}
  </div>
{/snippet}

{#snippet control(pack: Pack, index: number)}
  <div class="acts">
    <span class="seg3" role="radiogroup" aria-label="How much of {packName(pack)} to download">
      {#each LEVELS as level (level)}
        <button
          type="button"
          role="radio"
          aria-checked={pack.level === level}
          class:on={pack.level === level}
          disabled={!draft || working?.pack === null}
          onclick={(e) => {
            e.stopPropagation();
            setLevel(pack, level);
          }}>{LEVEL_LABEL[level]}</button
        >
      {/each}
    </span>
    {#if working?.pack === pack.path}
      <button
        type="button"
        class="sm"
        disabled={cancelling}
        onclick={(e) => {
          e.stopPropagation();
          cancelDownload();
        }}>{cancelling ? "Cancelling…" : "Cancel"}</button
      >
    {:else if plan}
      <span class="hint">{levelHint(plan, index, share)}</span>
    {/if}
  </div>
{/snippet}

{#snippet tree(files: PlanFile[], base: string, depth: number)}
  {@const allNodes = childrenOf(files, base)}
  {@const limit = folderLimits[base] ?? FOLDER_STEP}
  {#each allNodes.slice(0, limit) as n (n.path)}
    {@const whole = n.parts.cloud.bytes === 0}
    <div class="row" style:padding-left="{8 + depth * 14}px">
      {#if n.folder}
        <button
          type="button"
          class="caret"
          aria-label="{folders.has(n.path) ? 'Collapse' : 'Expand'} {n.path}"
          aria-expanded={folders.has(n.path)}
          onclick={() => (folders.has(n.path) ? folders.delete(n.path) : folders.add(n.path))}
        >
          <Icon name={folders.has(n.path) ? "folderOpen" : "folder"} />
        </button>
      {:else}
        <span class="ic" title={n.onDiskBytes ? "On this PC" : "In the cloud"}>{#if !n.onDiskBytes}<Icon name="cloud" />{/if}</span>
      {/if}
      <span class="nm" class:mono={!n.folder} title={n.path}>{n.name}{n.folder ? "/" : ""}</span>
      {@render bar(n.parts, n.bytes, 0, true)}
      <span class="sz">{share(n.bytes)}{n.folder ? ` · ${n.files.toLocaleString()}` : ""}</span>
      {#if partial && !whole}
        <button type="button" class="sm" aria-label="Keep {n.path}" onclick={() => keep(n.path)}>Keep</button>
      {:else}
        <span></span>
      {/if}
    </div>
    {#if n.folder && folders.has(n.path)}
      {@render tree(under(files, n.path), n.path, depth + 1)}
    {/if}
  {/each}
  {#if allNodes.length > limit}
    <div class="row" style:padding-left="{8 + depth * 14}px">
      <button
        type="button"
        class="sm"
        onclick={() => (folderLimits = { ...folderLimits, [base]: limit + FOLDER_STEP })}
      >
        Show {Math.min(FOLDER_STEP, allNodes.length - limit)} more of {allNodes.length - limit}
      </button>
    </div>
  {/if}
{/snippet}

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
      <section class="sum" aria-label="Summary">
        <div class="donut" style:background={donut(plan, "var(--lfs-cloud)")}>
          <span>
            <b>{share(plan.onDisk.bytes)}</b>
            <small class="mu">on this PC<br />of {share(plan.total.bytes)}</small>
          </span>
        </div>
        <div class="big">
          {#if partial}
            <div class="title">
              <b>{share(plan.parts.cloud.bytes)} stays in the cloud</b>
              <span class="mu">· it comes down by itself when a scene you work on uses it</span>
              {#if planning && !working}<span class="mu">· updating…</span>{/if}
            </div>
          {:else}
            <div class="title">
              <b>{share(plan.freeable.bytes)} here isn't used by your scenes</b>
              {#if planning}<span class="mu">· updating…</span>{/if}
            </div>
            <p class="mu lead">Keep your scenes, Unity's must-haves and every model's shape; leave the rest in the cloud until a scene needs it.</p>
          {/if}
          <div class="legend">
            {#each PARTS as part (part)}
              {#if plan.parts[part].bytes || part === "scenes" || part === "cloud"}
                <div title={PART_ABOUT[part]}><i class={part}></i><span>{PART_LABEL[part]}</span><span class="v">{share(plan.parts[part].bytes)}</span></div>
              {/if}
            {/each}
          </div>
          {#if partial && plan.toDownload.files > 0 && !working}
            <div class="todo">
              <span>Your scenes use {share(plan.toDownload.bytes)} that isn't here yet.</span>
              <button type="button" class="sm pri" onclick={() => choose(draft!, "Downloading what your scenes use…")}>Download {share(plan.toDownload.bytes)}</button>
            </div>
          {/if}
          {#if !partial}
            <div><button type="button" class="pri" disabled={!!working || planning} onclick={makePartial}>Keep only what I use · free {share(plan.freeable.bytes)}</button></div>
          {/if}
        </div>
      </section>

      <section class="scenes" aria-label="Your scenes">
        <div class="hd">Your scenes<span class="r mu">switch one off to stop following it</span></div>
        <div class="sc">
          {#each chips.chips as s (s.path)}
            <span class="scn" class:off={!s.on} title={s.path}>
              <button type="button" class="tg" role="switch" aria-checked={s.on} aria-label="Follow {stem(s.path)}" onclick={() => switchScene(s, !s.on)}></button>
              {stem(s.path)}
              {#if s.edited}<span class="chip w">edited</span>{/if}
              <span class="s">{s.on ? "" : "+"}{share(s.alone.bytes)}</span>
              {#if !s.on && !s.build && !s.open}
                <button type="button" class="x" aria-label="Remove {stem(s.path)}" onclick={() => choose(withoutScene(draft!, s.path), "Saving…")}><Icon name="close" /></button>
              {/if}
            </span>
          {/each}
          {#each chips.offers as s (s.path)}
            <button type="button" class="scn offer" title={s.path} onclick={() => switchScene(s, true)}>
              Open in Unity: {stem(s.path)} · follow? <span class="s">+{share(s.alone.bytes)}</span>
            </button>
          {/each}
          {#if adding === null}
            <button type="button" class="scn add" onclick={() => (adding = "")}>+ Add a scene</button>
          {:else}
            <form class="addf" onsubmit={addScene}>
              <SuggestInput bind:value={adding} suggestions={sceneChoices} label="Add a scene or prefab" placeholder="Scene or prefab path…" />
              <button type="submit" class="sm" disabled={!adding.trim()}>Add</button>
              <button type="button" class="sm" onclick={() => (adding = null)}>Cancel</button>
            </form>
          {/if}
        </div>
        {#if plan.missing.length}
          <p class="warn">Not in the repo: {plan.missing.join(", ")}</p>
        {/if}
      </section>

      <div class="filter">
        <input class="find" type="search" placeholder="Find a pack, prop or file…" aria-label="Find a pack, prop or file" bind:value={query} />
        {#each counts as [f, n] (f)}
          <button type="button" class="pill" class:on={filter === f} aria-pressed={filter === f} onclick={() => (filter = f)}>{FILTER_LABEL[f]} {n}</button>
        {/each}
        <span class="sp"></span>
        <span class="mu">by size</span>
      </div>

      <div class="shelf">
        <div class="cards">
          {#each cards as i (plan.packs[i].path)}
            {@const pack = plan.packs[i]}
            {@const busy = working?.pack === pack.path}
            <div
              class="card"
              class:busy
              role="button"
              tabindex="0"
              aria-label="Open {packName(pack)}"
              onclick={() => (opened = pack.path)}
              onkeydown={(e) => {
                if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) {
                  e.preventDefault();
                  opened = pack.path;
                }
              }}
            >
              <div class="pics" aria-hidden="true">
                {#each [0, 1, 2] as slot (slot)}
                  <div title={pack.prefabs[slot] ? stem(pack.prefabs[slot]) : ""}>
                    <ClayPicture {repoId} path={drawable(pack, slot)} signal={pictures.signal} />
                  </div>
                {/each}
              </div>
              <div class="body">
                <div class="t">
                  <b title={pack.path}>{packName(pack)}</b>
                  {#if pack.new}<span class="chip w">new</span>{/if}
                  {#if pack.sandbox}<span class="chip">sandbox</span>{/if}
                  <span class="m">{share(pack.total.bytes)}</span>
                </div>
                {@render bar(pack.parts, pack.total.bytes, pack.freeable.bytes)}
                <div class="why">
                  {#if busy}
                    {working?.label}{progress ? ` ${progress.percent}%` : ""}
                  {:else}
                    {why(pack, share)}
                  {/if}
                </div>
                {@render control(pack, i)}
              </div>
            </div>
          {:else}
            <p class="mu">No pack matches.</p>
          {/each}
        </div>

        {#if openIndex >= 0}
          {@const pack = plan.packs[openIndex]}
          <div class="panel" role="region" aria-label="{packName(pack)} files">
            <div class="phead">
              <button type="button" class="sm" aria-label="Back to the packs" onclick={() => (opened = null)}><Icon name="caret" /></button>
              <b>{packName(pack)}</b>
              <span class="mu">{share(pack.total.bytes)} · {pack.path}</span>
              <span class="sp"></span>
              {@render control(pack, openIndex)}
            </div>
            <div class="rows">
              {@render tree(openPackFiles, pack.path, 0)}
            </div>
          </div>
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
        <b>Free {share(plan.freeable.bytes)}</b>
        <span class="mu">· {giveBack.slice(0, 3).map((g) => `${g.name} ${share(g.bytes)}`).join(", ")}{giveBack.length > 3 ? ", …" : ""}</span>
        {#if plan.unityOpen}<span class="warn">Unity has {repoName} open: close it to free space. Downloads still work.</span>{/if}
      </span>
    {:else}
      <span class="mu foot">Sizes in GB = GiB.</span>
    {/if}
    <span class="sp"></span>
    <button type="button" class="sm ghost" aria-expanded={details} onclick={() => (details = !details)}>Details</button>
    <button type="button" onclick={close}>Close</button>
    {#if plan && partial && plan.freeable.bytes > 0}
      <button type="button" class="pri" disabled={!!working || plan.unityOpen} onclick={free}>Free {share(plan.freeable.bytes)}</button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .lfs {
    --lfs-scenes: #56b4e9;
    --lfs-always: #2fd3a0;
    --lfs-kept: #f0c040;
    --lfs-shapes: #e59bc8;
    --lfs-cloud: var(--hover);
    display: grid;
    gap: 12px;
    min-width: 0;
  }
  .mu {
    color: var(--muted);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    font: 600 10px var(--mono);
    padding: 1px 6px;
    border-radius: 9px;
    white-space: nowrap;
    background: var(--hover);
    color: var(--muted);
    vertical-align: middle;
  }
  .chip.w {
    background: var(--warn);
    color: var(--warn-ink);
  }
  .sum {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 18px;
    align-items: center;
  }
  .donut {
    width: 120px;
    height: 120px;
    border-radius: 50%;
    display: grid;
    place-items: center;
  }
  .donut > span {
    width: 84px;
    height: 84px;
    border-radius: 50%;
    background: var(--panel);
    display: grid;
    place-content: center;
    text-align: center;
    line-height: 1.2;
  }
  .donut b {
    font-size: 16px;
  }
  .donut small {
    font-size: 10.5px;
  }
  .big {
    display: grid;
    gap: 8px;
    min-width: 0;
  }
  .title b {
    font-size: 15px;
  }
  .lead {
    margin: 0;
    font-size: 12px;
  }
  .legend {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 4px 14px;
    font-size: 12px;
  }
  .legend div {
    display: grid;
    grid-template-columns: 10px minmax(0, 1fr) auto;
    gap: 7px;
    align-items: center;
  }
  .legend i {
    width: 10px;
    height: 10px;
    border-radius: 3px;
  }
  .legend .v {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .legend i.cloud {
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .scenes {
    border-top: 1px solid var(--line);
    padding-top: 8px;
    min-width: 0;
  }
  .todo {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  .hd {
    display: flex;
    font: 600 10px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
    margin-bottom: 6px;
  }
  .hd .r {
    margin-left: auto;
    text-transform: none;
    letter-spacing: 0;
    font: 11.5px var(--body);
  }
  .sc {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .scn {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    padding: 3px 8px 3px 4px;
    border: 1px solid var(--line);
    border-radius: 14px;
    font-size: 12px;
    background: var(--bg);
    color: var(--fg);
  }
  .scn .s {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .scn.off {
    color: var(--muted);
  }
  .scn.add {
    border-style: dashed;
    color: var(--muted);
    padding-left: 8px;
    cursor: pointer;
  }
  .scn.offer {
    border-color: var(--warn-ink);
    background: var(--warn);
    color: var(--warn-ink);
    padding-left: 8px;
    cursor: pointer;
  }
  .tg {
    width: 24px;
    height: 14px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: var(--lfs-scenes);
    position: relative;
    cursor: pointer;
  }
  .tg::after {
    content: "";
    position: absolute;
    top: 2px;
    right: 2px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--panel);
  }
  .scn.off .tg {
    background: var(--line);
  }
  .scn.off .tg::after {
    right: auto;
    left: 2px;
    background: var(--muted);
  }
  .x {
    padding: 0 2px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  .addf {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    min-width: 320px;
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
  .pill {
    height: 22px;
    padding: 0 9px;
    border-radius: 11px;
    font-size: 11.5px;
  }
  .pill.on {
    background: var(--sel);
    border-color: var(--accent);
  }
  .sp {
    flex: 1;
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
  .card {
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bg);
    overflow: hidden;
    cursor: pointer;
    text-align: left;
    display: grid;
  }
  .card:hover,
  .card:focus-visible {
    border-color: var(--accent);
  }
  .pics {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 1px;
    background: var(--line);
  }
  .pics div {
    height: 58px;
    display: grid;
    place-items: center;
    background: var(--hover);
    color: var(--muted);
  }
  .body {
    display: grid;
    gap: 6px;
    padding: 8px 10px 9px;
  }
  .t {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
  }
  .t b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .t .m {
    margin-left: auto;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .why {
    font-size: 11.5px;
    color: var(--muted);
    min-height: 16px;
  }
  .card.busy .why {
    color: var(--fg);
  }
  .g {
    height: 8px;
    border-radius: 4px;
    background: var(--lfs-cloud);
    box-shadow: inset 0 0 0 1px var(--line);
    overflow: hidden;
    display: flex;
  }
  .g.thin {
    height: 5px;
  }
  .g i,
  .legend i {
    display: block;
    height: 100%;
  }
  i.scenes {
    background: var(--lfs-scenes);
  }
  i.always {
    background: var(--lfs-always);
  }
  i.kept {
    background: var(--lfs-kept);
  }
  i.shapes {
    background: var(--lfs-shapes);
  }
  i.cloud {
    background: var(--lfs-cloud);
  }
  i.freeable {
    background: repeating-linear-gradient(135deg, var(--muted) 0 2px, transparent 2px 5px);
  }
  .acts {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .seg3 {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 5px;
    overflow: hidden;
  }
  .seg3 button {
    height: 22px;
    padding: 0 9px;
    border: 0;
    border-radius: 0;
    font-size: 11.5px;
    background: none;
  }
  .seg3 button + button {
    border-left: 1px solid var(--line);
  }
  .seg3 button.on {
    background: var(--sel);
    color: var(--fg);
    font-weight: 600;
  }
  .hint {
    margin-left: auto;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  .acts .sm {
    margin-left: auto;
  }
  .panel {
    position: absolute;
    inset: 0;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    overflow: hidden;
  }
  .phead {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
    min-width: 0;
  }
  .phead .mu {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .phead .acts {
    flex: none;
  }
  .rows {
    overflow: auto;
    padding: 4px 0;
  }
  .row {
    display: grid;
    grid-template-columns: 18px minmax(0, 1fr) 120px 110px 54px;
    gap: 8px;
    align-items: center;
    padding-block: 2px;
    padding-right: 10px;
  }
  .caret {
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .ic {
    color: var(--muted);
    text-align: center;
  }
  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mono {
    font: 11.5px var(--mono);
  }
  .sz {
    font: 11px var(--mono);
    color: var(--muted);
    text-align: right;
    white-space: nowrap;
  }
  .sm {
    height: 22px;
    padding: 0 8px;
    font-size: 11.5px;
  }
  .ghost {
    background: none;
  }
  .warn {
    margin: 4px 0 0;
    color: var(--warn-ink);
    font-size: 11.5px;
  }
  .free {
    display: grid;
    font-size: 12px;
    min-width: 0;
  }
  .free .warn {
    margin: 0;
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
  @media (max-width: 760px) {
    .sum {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
