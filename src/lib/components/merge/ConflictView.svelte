<script lang="ts">
  import type { Snippet } from "svelte";
  import { untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import {
    unityPostMergeCheck,
    type LfsLock,
    type MergeSide,
    type MergeState,
    type UnityInfo,
    type RowPick,
    type UnityIntegrityIssue,
  } from "$lib/api";
  import { StopPicks } from "$lib/merge/heldPicks";
  import { groupByKind } from "$lib/merge/resolve";
  import { prefs, setPaneSize } from "$lib/prefs.svelte";
  import { isUnityYaml } from "$lib/unity";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import ConflictList from "./ConflictList.svelte";
  import MergeSummary from "./MergeSummary.svelte";
  import SidePick from "./SidePick.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import TextMerge from "./TextMerge.svelte";
  import UnityMergeTable from "./UnityMergeTable.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";

  let {
    repoId,
    merge,
    stop = "",
    revision,
    branch,
    message = $bindable(),
    busy = false,
    suspended = false,
    unityInfo = null,
    locks = [],
    onresolvewith,
    onresolveside,
    onresolveunity,
    oncommit,
    onsetupSmartMerge,
    onremergeUnity,
    onconfirmVerify,
    children,
    whenResolved,
  }: {
    /** Shown instead of the merge summary once every file is resolved (a rebase's Continue). */
    whenResolved?: Snippet;
    repoId: number;
    merge: MergeState;
    /** The rebase step or picked commit it stopped on: picks don't carry over to the next. */
    stop?: string;
    revision: number;
    /** The current branch: "yours". */
    branch: string;
    message: string;
    busy?: boolean;
    suspended?: boolean;
    unityInfo?: UnityInfo | null;
    locks?: LfsLock[];
    /** Resolve to whether the write worked. */
    onresolvewith: (path: string, content: string, how: string) => Promise<boolean>;
    onresolveside: (path: string, side: MergeSide) => Promise<boolean>;
    onresolveunity?: (path: string, picks: RowPick[]) => Promise<boolean>;
    oncommit: () => void;
    onsetupSmartMerge?: () => void;
    onremergeUnity?: () => void;
    onconfirmVerify?: (path: string, fileId: string | null, property: string | null, confirmed: boolean) => void;
    /** Shown instead of the resolver (the op log, Ctrl+3). */
    children?: Snippet;
  } = $props();

  /** Files in list order (grouped by kind). */
  const ordered = $derived(groupByKind(merge.conflicts).flatMap((g) => g.conflicts));
  const left = $derived(ordered.filter((c) => !c.resolved));
  const unityVerify = $derived(merge.unityVerify ?? []);
  const unconfirmedCount = $derived(
    unityVerify.reduce((acc, f) => acc + f.verify.filter((v) => !v.confirmed).length, 0),
  );

  let chosen = $state<string | null>(null);
  const selected = $derived(ordered.find((c) => c.path === chosen) ?? left[0] ?? null);
  /** Text files git couldn't merge as text after all. */
  const sidePickOnly = new SvelteSet<string>();
  /** Unity YAML files the user switched to Text. */
  const textMode = new SvelteSet<string>();
  /** Why a Unity file can't be merged by property. */
  const propertyRefusals = new SvelteMap<string, string>();
  /** LFS Unity YAML files the user chose to merge by property (R9). */
  const propertyMode = new SvelteSet<string>();
  const stopKey = $derived(`${repoId}:${stop}:${merge.theirs ?? ""}:${merge.conflicts.map((c) => c.path).join("\0")}`);
  const picks = $derived.by(() => {
    void stopKey;
    return new StopPicks();
  });
  let lastMergeKey = "";

  $effect(() => {
    const key = stopKey;
    untrack(() => {
      if (key !== lastMergeKey) {
        lastMergeKey = key;
        sidePickOnly.clear();
        textMode.clear();
        propertyRefusals.clear();
        propertyMode.clear();
        chosen = null;
      }
    });
  });

  const refusal = $derived(selected ? (propertyRefusals.get(selected.path) ?? null) : null);

  let postIssues = $state<UnityIntegrityIssue[] | null>(null);
  let postCheckedCount = $state(0);
  let postError = $state<string | null>(null);
  const repoProgress = getRepoProgress();

  $effect(() => {
    postError = null;
    if (left.length > 0) {
      postIssues = null;
      postCheckedCount = 0;
      return;
    }
    const unityPaths = Array.from(
      new Set([
        ...ordered.map((c) => c.path).filter(isUnityYaml),
        ...unityVerify.map((f) => f.path).filter(isUnityYaml),
      ]),
    );
    if (unityPaths.length === 0) {
      postIssues = null;
      postCheckedCount = 0;
      return;
    }
    const id = repoId;
    const rev = revision;
    let stale = false;
    repoProgress.activity("Checking Unity merge…", () => unityPostMergeCheck(id, unityPaths)).then(
      (issues) => {
        if (!stale && repoId === id && revision === rev) {
          postIssues = issues;
          postCheckedCount = unityPaths.length;
        }
      },
      (err) => {
        if (!stale) {
          postIssues = null;
          postCheckedCount = 0;
          postError = String(err);
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  const theirsLabel = $derived(merge.theirs ?? "MERGE_HEAD");

  /** After a pick, the next file still waiting (after this one, then from the top). */
  function advance(from: string) {
    if (chosen !== null && chosen !== from) {
      return;
    }
    const at = ordered.findIndex((c) => c.path === from);
    const next = [...ordered.slice(at + 1), ...ordered.slice(0, at)].find((c) => !c.resolved);
    chosen = next?.path ?? null;
  }

  async function withText(path: string, content: string, label: string) {
    if (await onresolvewith(path, content, label)) {
      advance(path);
    }
  }

  async function withSide(path: string, side: MergeSide) {
    if (await onresolveside(path, side)) {
      advance(path);
    }
  }

  async function withUnityPicks(path: string, picks: RowPick[]) {
    if (onresolveunity && (await onresolveunity(path, picks))) {
      advance(path);
    }
  }

  let cvEl = $state<HTMLElement | null>(null);
  let listWrap = $state<HTMLElement | null>(null);

  function measuredConflictListW(): number {
    return prefs.panes.conflictListWidth ?? (Math.round(listWrap?.getBoundingClientRect().width || 0) || 272);
  }

  function clampConflictList(w: number): number {
    const maxW = Math.min(460, Math.max(180, (cvEl?.clientWidth || 1000) - 320));
    return Math.max(180, Math.min(maxW, Math.round(w)));
  }
</script>

{#snippet unityTools()}
  {#if selected && onresolveunity}
    {@const path = selected.path}
    {@const asText = textMode.has(path) || !!refusal}
    <Seg
      label="Merge"
      size="xs"
      options={[
        { value: "property", label: "By property", disabled: !!refusal, title: refusal ?? undefined },
        { value: "text", label: "Text" },
      ]}
      value={asText ? "text" : "property"}
      onpick={(how) => (how === "text" ? textMode.add(path) : textMode.delete(path))}
    />
  {/if}
  {#if unityInfo?.isUnity}
    {#if !unityInfo.smartMergeConfigured && onsetupSmartMerge}
      <button
        type="button"
        class="sm"
        disabled={busy}
        title="Unity's own merge tool (UnityYAMLMerge) merges this repo's Unity files again, now and in later merges. Written to .git/config and .git/info/attributes only; .gitattributes stays as it is."
        onclick={onsetupSmartMerge}>Set up Smart Merge…</button
      >
    {:else if unityInfo.smartMergeConfigured && onremergeUnity}
      <button
        type="button"
        class="sm"
        disabled={busy}
        title="Merge every Unity file still in conflict again with Unity's own tool (UnityYAMLMerge)"
        onclick={onremergeUnity}>Run Smart Merge</button
      >
    {/if}
  {/if}
{/snippet}

<div
  class="cv"
  bind:this={cvEl}
  style:--cv-list-w={prefs.panes.conflictListWidth != null ? `${prefs.panes.conflictListWidth}px` : undefined}
>
  <div class="contents" data-pane="conflicts" bind:this={listWrap}>
    <ConflictList conflicts={ordered} selected={left.length ? (selected?.path ?? null) : null} onselect={(p) => (chosen = p)} />
  </div>
  <Splitter
    orientation="vertical"
    label="Resize conflicts list"
    measure={measuredConflictListW}
    onmove={(from, d) => setPaneSize("conflictListWidth", clampConflictList(from + d))}
    onreset={() => setPaneSize("conflictListWidth", null)}
  />
  <div class="res" data-pane="resolver">
    {#if children}
      {@render children()}
    {:else}
      {#if left.length === 0 && unityVerify.length > 0}
        <section class="verify-panel" aria-label="Smart Merge verification">
          {#each unityVerify as file (file.path)}
            <div class="vfile">
              <div class="vhead">
                <strong>{file.path}</strong>
                {#if file.verify.some((v) => !v.confirmed) && onconfirmVerify}
                  <button
                    type="button"
                    disabled={busy}
                    onclick={() => onconfirmVerify(file.path, null, null, true)}>Confirm all</button
                  >
                {/if}
              </div>
              {#if file.verify.length > 0}
                <ul class="vlist">
                  {#each file.verify as item (item.fileId + item.property)}
                    <li>
                      <label class="vrow">
                        <input
                          type="checkbox"
                          checked={item.confirmed}
                          disabled={busy || !onconfirmVerify}
                          onchange={(e) =>
                            onconfirmVerify?.(file.path, item.fileId, item.property, e.currentTarget.checked)}
                        />
                        <span class="vmeta">
                          <b>{item.objectName}</b> · <code>{item.property}</code>
                        </span>
                        <span class="vvals ab">
                          yours={item.ours ?? "∅"} · theirs={item.theirs ?? "∅"} → merged={item.merged ?? "∅"}
                        </span>
                      </label>
                    </li>
                  {/each}
                </ul>
              {/if}
              {#if file.autoMerged.length > 0}
                <details class="auto-merged">
                  <summary>Auto-merged cleanly ({plural(file.autoMerged.length, "property", "properties")})</summary>
                  <ul>
                    {#each file.autoMerged as am (am.fileId + am.property)}
                      <li>
                        <b>{am.objectName}</b> · <code>{am.property}</code> ({am.side}): <code>{am.value ?? "∅"}</code>
                      </li>
                    {/each}
                  </ul>
                </details>
              {/if}
            </div>
          {/each}
        </section>
      {/if}

      {#if postError}
        <section class="post-check post-bad" role="alert" aria-label="Post-merge Unity check">
          <Icon name="warning" /> The post-merge check couldn't run: {postError}
        </section>
      {:else if left.length === 0 && postIssues !== null && postCheckedCount > 0}
        <section
          class="post-check"
          class:post-bad={postIssues.length > 0}
          aria-label="Post-merge Unity check"
        >
          {#if postIssues.length === 0}
            <span><Icon name="check" /> Post-merge check passed: {postCheckedCount} Unity {postCheckedCount === 1 ? "file" : "files"} verified (no duplicate fileIDs or broken references).</span>
          {:else}
            <strong><Icon name="warning" /> Post-merge check found {postIssues.length} Unity YAML {postIssues.length === 1 ? "issue" : "issues"}</strong>
            <ul>
              {#each postIssues as issue, i (`${issue.path}-${issue.kind}-${issue.fileId ?? ""}-${issue.detail}-${i}`)}
                <li><code>{issue.path}</code>: {issue.detail}</li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}

      {#if left.length === 0 && whenResolved}
        {@render whenResolved()}
      {:else if left.length === 0}
        <MergeSummary conflicts={ordered} {unconfirmedCount} bind:message {busy} {oncommit} />
      {:else if selected?.resolved}
        <div class="ph"><span class="name">{selected.path}</span><span class="ct">· resolved</span></div>
        <div class="empty">
          <b>Resolved: {selected.how ?? "staged"}</b>
          <span>Ctrl+Z undoes the last pick and brings its conflict back.</span>
          <span><button onclick={() => advance(selected.path)}>Next conflict</button></span>
        </div>
      {:else if selected}
        {#key `${stopKey}:${selected.path}`}
          {#if selected.kind === "binary" && onresolveunity && propertyMode.has(selected.path)}
            <UnityMergeTable
              {repoId}
              path={selected.path}
              {revision}
              yoursLabel={branch}
              {theirsLabel}
              {busy}
              {suspended}
              held={picks.property(selected.path)}
              onresolve={(chosenRows) => withUnityPicks(selected.path, chosenRows)}
              onback={() => propertyMode.delete(selected.path)}
              onfallbacktext={(reason) => {
                propertyMode.delete(selected.path);
                propertyRefusals.set(selected.path, reason);
              }}
            />
          {:else if selected.kind === "binary" || sidePickOnly.has(selected.path)}
            <SidePick
              {repoId}
              path={selected.path}
              {revision}
              yoursLabel={branch}
              {theirsLabel}
              {busy}
              {suspended}
              lock={locks.find((l) => l.path === selected.path) ?? null}
              note={refusal}
              onpick={(side) => withSide(selected.path, side)}
              onmergebyproperty={onresolveunity && isUnityYaml(selected.path)
                ? () => propertyMode.add(selected.path)
                : undefined}
            />
          {:else if selected.kind === "unityYaml" && onresolveunity && !textMode.has(selected.path) && !propertyRefusals.has(selected.path)}
            <UnityMergeTable
              {repoId}
              path={selected.path}
              {revision}
              yoursLabel={branch}
              {theirsLabel}
              {busy}
              {suspended}
              held={picks.property(selected.path)}
              onresolve={(chosenRows) => withUnityPicks(selected.path, chosenRows)}
              tools={unityTools}
              onfallbacktext={(reason) => propertyRefusals.set(selected.path, reason)}
            />
          {:else}
            <TextMerge
              {repoId}
              path={selected.path}
              {revision}
              note={refusal}
              tools={selected.kind === "unityYaml" ? unityTools : undefined}
              yoursLabel={branch}
              {theirsLabel}
              {busy}
              {suspended}
              held={picks.text(selected.path)}
              onsave={(content, label) => withText(selected.path, content, label)}
              onunmergeable={(file) => sidePickOnly.add(file)}
            />
          {/if}
        {/key}
      {/if}
    {/if}
  </div>
</div>

<style>
  .cv {
    --cv-list-w: 17rem;
    display: grid;
    grid-template-columns: min(var(--cv-list-w), 45vw) 5px minmax(0, 1fr);
    min-height: 0;
    height: 100%;
  }
  @media (max-width: 680px) {
    .cv {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(140px, 34%) minmax(0, 1fr);
    }
    .cv > :global([role="separator"]) {
      display: none;
    }
  }
  .contents {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .res {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .verify-panel {
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    display: grid;
    gap: 8px;
  }
  .vfile {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 8px 10px;
  }
  .vhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
  }
  .vlist {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }
  .vrow {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }
  .auto-merged {
    margin-top: 6px;
    font-size: 11.5px;
    color: var(--muted);
  }
  .auto-merged ul {
    margin: 4px 0 0;
    padding-left: 18px;
  }
  .ph .name {
    text-transform: none;
    letter-spacing: 0;
  }
  .post-check {
    padding: 7px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--add);
    color: var(--add-ink);
    font-size: 12px;
  }
  .post-check.post-bad {
    background: var(--warn);
    color: var(--warn-ink);
  }
  .post-check ul {
    margin: 4px 0 0;
    padding-left: 18px;
  }
</style>
