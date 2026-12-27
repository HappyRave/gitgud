<script lang="ts">
  import type { RepoComposition } from "$lib/composition/composition.svelte";
  import { kindSlices, languageSlices, percentText, sumBytes, sumFiles } from "$lib/composition/shares";
  import { formatBytes, plural } from "$lib/text";
  import LoadingBar from "./LoadingBar.svelte";
  import Seg from "./Seg.svelte";

  let { name, repoId, composition }: { name: string; repoId: number; composition: RepoComposition } = $props();

  type Mode = "code" | "files";
  const MODES = [
    { value: "code", label: "Code", title: "Programming and markup languages, as GitHub counts them" },
    { value: "files", label: "Files", title: "Every file by weight" },
  ] as const;
  const FOLDERS_SHOWN = 4;

  let picked = $state<Mode>("code");

  const made = $derived(composition.value);
  const hasCode = $derived(!!made?.code.length);
  const mode = $derived<Mode>(hasCode ? picked : "files");
  const shares = $derived(made ? (mode === "code" ? made.code : made.kinds) : []);
  const slices = $derived(mode === "code" ? languageSlices(shares) : kindSlices(shares));

  const note = $derived.by(() => {
    if (!made) {
      return "";
    }
    const files = plural(sumFiles(shares), "file");
    if (mode === "code") {
      const languages = shares.length > slices.length ? ` · ${shares.length} languages` : "";
      return `${files}${languages} · docs, packages and generated files left out`;
    }
    const lfs = made.lfsFiles ? "LFS files at their real size" : "no LFS files";
    return `${files} · ${lfs}${hasCode ? "" : " · no code found"}`;
  });

  const disk = $derived(composition.disk.of(repoId));
  const folders = $derived(disk.space?.ignored ?? []);
  const more = $derived(folders.slice(FOLDERS_SHOWN));
  const onDisk = $derived(disk.space ? sumBytes(folders) + disk.space.looseBytes + disk.space.gitBytes : 0);
</script>

<div class="made-of">
  <div class="head">
    <b class="cut" title={name}>{name}</b>
    {#if made}
      <span class="sub">{formatBytes(sumBytes(shares))}</span>
    {:else if !composition.error}
      <span class="sub">reading files…</span>
    {/if}
    <span class="sp"></span>
    {#if hasCode}
      <Seg label="What to count" options={MODES} value={mode} size="xs" onpick={(m) => (picked = m)} />
    {/if}
  </div>

  {#if made && slices.length}
    <div class="bar" aria-hidden="true">
      {#each slices as s (s.name)}
        <i style:flex="{s.percent} 0 0" style:background={s.color} title="{s.name} {percentText(s.percent)}"></i>
      {/each}
    </div>
    <ul class="list">
      {#each slices as s (s.name)}
        <li title={plural(s.files, "file")}>
          <span class="sw" style:background={s.color} aria-hidden="true"></span>
          <span class="cut">{s.name}</span>
          <span class="size">{formatBytes(s.bytes)}</span>
          <b>{percentText(s.percent)}</b>
        </li>
      {/each}
    </ul>
    <p class="note">{note}</p>
  {:else if made && !made.missing}
    <p class="note">Nothing committed yet.</p>
  {:else if !made && !composition.error}
    <div class="bar job-sweep" role="progressbar" aria-label="Reading files…"></div>
  {/if}
  {#if made?.missing}
    <p class="note">{plural(made.missing, "file")} of this partial clone not downloaded, so not counted</p>
  {/if}
  {#if composition.error}
    <p class="err" role="alert">
      Couldn't read the files: {composition.error}
      <button type="button" class="link" onclick={() => composition.retry()}>Try again</button>
    </p>
  {/if}

  <section class="disk" aria-label="On this disk">
    <div class="head">
      <span class="ttl">On this disk</span>
      {#if disk.space}<span class="sub">{formatBytes(onDisk)}</span>{/if}
      <span class="sp"></span>
      {#if !disk.measuring}
        <button type="button" class="xs" onclick={() => composition.disk.measure(repoId)}>
          {disk.error ? "Try again" : disk.space ? "Measure again" : "Measure"}
        </button>
      {/if}
    </div>
    {#if disk.measuring}
      <LoadingBar stacked label="Measuring…" />
    {:else if !disk.space && !disk.error}
      <p class="note">Ignored folders and git's own data. Walks the disk, so big folders take a while.</p>
    {/if}
    {#if disk.error}
      <p class="err" role="alert">Couldn't measure: {disk.error}</p>
    {/if}
    {#if disk.space && !disk.measuring}
      <dl>
        {#each folders.slice(0, FOLDERS_SHOWN) as f (f.path)}
          <dt class="cut path" title="{f.path}/, ignored by git">{f.path}/</dt>
          <dd>{formatBytes(f.bytes)}</dd>
        {/each}
        {#if more.length}
          <dt class="mu">{plural(more.length, "more folder")}</dt>
          <dd class="mu">{formatBytes(sumBytes(more))}</dd>
        {/if}
        {#if disk.space.looseBytes}
          <dt>Other ignored files</dt>
          <dd>{formatBytes(disk.space.looseBytes)}</dd>
        {/if}
        <dt>Git's own data</dt>
        <dd>{formatBytes(disk.space.gitBytes)}</dd>
      </dl>
      {#if disk.space.unread}
        <p class="note">{plural(disk.space.unread, "folder")} couldn't be read, so not counted</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  .made-of {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 9px;
    width: 320px;
    max-width: 100%;
    font: 12px/1.4 var(--body);
    color: var(--fg);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .head b {
    min-width: 0;
    font: 600 13px var(--display);
  }
  .ttl {
    font-weight: 600;
  }
  .sub {
    flex: none;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .sp {
    flex: 1;
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 10px;
    border-radius: 5px;
    overflow: hidden;
    background-color: var(--line);
  }
  .bar:has(i) {
    background-color: transparent;
  }
  .bar i {
    min-width: 3px;
  }
  .list {
    display: grid;
    gap: 1px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 14px minmax(0, 1fr) auto 7.5ch;
    gap: 6px;
    align-items: center;
    padding: 2px 5px;
    margin: 0 -5px;
    border-radius: 4px;
  }
  li:hover {
    background: var(--hover);
  }
  li b,
  dd {
    font: 600 11.5px var(--mono);
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .sw {
    width: 9px;
    height: 9px;
    border-radius: 2.5px;
  }
  .size {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .note,
  .err {
    margin: 0;
    font-size: 11px;
  }
  .note,
  .mu {
    color: var(--muted);
    text-wrap: pretty;
  }
  .err {
    color: var(--bad-ink);
    overflow-wrap: anywhere;
  }
  .disk {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 5px;
    padding-top: 9px;
    border-top: 1px solid var(--line);
  }
  dl {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 3px 10px;
    align-items: baseline;
    margin: 0;
  }
  dd {
    margin: 0;
  }
  .path {
    font: 11.5px var(--mono);
  }
</style>
