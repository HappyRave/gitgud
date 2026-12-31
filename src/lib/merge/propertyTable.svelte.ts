import { untrack } from "svelte";
import {
  propertyMerge,
  propertyMergeCheck,
  propertyMergeDraft,
  type MergeCheck,
  type MergeRow,
  type PropertyMerge,
} from "$lib/api";
import { setModelShading } from "$lib/prefs.svelte";
import type { RepoProgressContext } from "$lib/repo/activity";
import { sameData } from "$lib/util";
import { whileFresh, whileFreshAfter } from "$lib/whileFresh";
import type { PropertyPicks } from "./heldPicks";
import { type Choice, type Filter, choiceOf, matches, picksSince, toPicks } from "./property";
import { ResultDraft } from "./resultDraft.svelte";

/** One-sided rows shown at first, doubled per "Show more". */
const ONE_SIDED = 400;
/** Clashes shown at first, and added per "Show more". */
const CLASH_STEP = 200;
/** Picks made in a row are checked once. */
const CHECK_AFTER_MS = 250;

export interface PropertyFile {
  readonly repoId: number;
  readonly path: string;
  /** The file's picks, kept by whoever shows the table while another file shows. */
  readonly held: PropertyPicks;
}

/** A Unity file's changes to merge by property: the rows shown, the pick of each, and the result they make. */
export class PropertyTable {
  merge = $state.raw<PropertyMerge | null>(null);
  filter = $state<Filter>("all");
  currentId = $state<string | null>(null);
  editing = $state<{ id: string; opened: string; value: string } | null>(null);
  check = $state.raw<MergeCheck | null>(null);
  checkError = $state<string | null>(null);
  resultOpen = $state(false);
  #oneSidedLimit = $state(ONE_SIDED);
  #clashLimit = $state(CLASH_STEP);

  readonly rows = $derived(this.merge?.rows ?? []);
  readonly totalClashes = $derived(this.rows.filter((r) => r.source === "clash").length);
  readonly #matching = $derived(this.rows.filter((r) => matches(r, this.filter)));
  readonly #allClashes = $derived(this.#matching.filter((r) => r.source === "clash"));
  readonly #allOneSided = $derived(this.#matching.filter((r) => r.source !== "clash"));
  /** The clashes shown, always down to the current one. */
  readonly clashes = $derived.by(() => {
    const at = this.#allClashes.findIndex((r) => r.id === this.currentId);
    return this.#allClashes.slice(0, Math.max(this.#clashLimit, at + 1));
  });
  readonly clashesHidden = $derived(this.#allClashes.length - this.clashes.length);
  readonly oneSidedCount = $derived(this.#allOneSided.length);
  readonly oneSided = $derived(this.#allOneSided.slice(0, this.#oneSidedLimit));
  readonly #navigable = $derived([...this.clashes, ...this.oneSided]);
  readonly current = $derived(this.#navigable.find((r) => r.id === this.currentId) ?? null);
  /** Clashes without a pick. */
  readonly left = $derived(this.rows.filter((r) => r.source === "clash" && !this.picks.has(r.id)).length);
  /** How many changes the result takes from each side, and how many were typed. */
  readonly kept = $derived.by(() => {
    const kept = { yours: 0, theirs: 0, edited: 0 };
    for (const row of this.rows) {
      const choice = this.choiceOf(row);
      if (choice) {
        kept[typeof choice === "object" ? "edited" : choice] += 1;
      }
    }
    return kept;
  });

  readonly draft: ResultDraft;
  /** Picks changed since the 3D result was built. */
  readonly since = $derived.by(() => (this.draft.built ? picksSince(this.rows, this.draft.built.picks, this.picks) : 0));
  readonly has3d = $derived.by(() => /\.(unity|prefab)$/i.test(this.#file.path));

  readonly #file: PropertyFile;
  readonly #activity: RepoProgressContext["activity"];
  #loadedFile = "";

  constructor(file: PropertyFile, activity: RepoProgressContext["activity"]) {
    this.#file = file;
    this.#activity = activity;
    this.draft = new ResultDraft((picks) =>
      activity("Drafting merged Unity file…", () => propertyMergeDraft(file.repoId, file.path, toPicks(this.rows, picks))),
    );
  }

  get picks() {
    return this.#file.held.picks;
  }

  choiceOf(row: MergeRow): Choice | null {
    return choiceOf(row, this.picks);
  }

  /** Reads the three versions again; `onfail` hears why the file can't be merged by property. */
  load(onfail: (err: unknown) => void): () => void {
    const { repoId, path } = this.#file;
    untrack(() => this.#start(`${repoId}:${path}`));
    return whileFresh(
      this.#activity("Loading property merge…", () => propertyMerge(repoId, path)),
      (merge) => this.#show(merge),
      onfail,
    );
  }

  #start(file: string) {
    if (!this.has3d) {
      this.resultOpen = false;
    }
    if (file === this.#loadedFile) {
      return;
    }
    this.#loadedFile = file;
    this.editing = null;
    this.merge = null;
    this.filter = "all";
    this.#oneSidedLimit = ONE_SIDED;
    this.#clashLimit = CLASH_STEP;
    this.currentId = null;
    this.check = null;
    this.checkError = null;
    this.draft.reset();
  }

  #show(merge: PropertyMerge) {
    // A status read that left the conflict as it was keeps the picks' check and the 3D result.
    if (sameData(merge, this.merge)) {
      return;
    }
    const { held } = this.#file;
    const byId = new Map(merge.rows.map((r) => [r.id, r]));
    const pickedOn = new Map(held.on?.path === merge.path ? held.on.rows.map((r) => [r.id, r]) : []);
    for (const id of [...held.picks.keys()]) {
      if (!byId.has(id) || !sameData(byId.get(id), pickedOn.get(id))) {
        held.picks.delete(id);
      }
    }
    held.on = merge;
    this.merge = merge;
    if (this.editing && !byId.has(this.editing.id)) {
      this.editing = null;
    }
    if (!this.currentId || !byId.has(this.currentId)) {
      this.currentId = merge.rows[0]?.id ?? null;
    }
    this.draft.reset();
    if (this.resultOpen) {
      this.build();
    }
  }

  /** Checks the result's integrity once every clash has a pick. */
  checkResult(): (() => void) | undefined {
    if (!this.merge || this.left > 0) {
      this.check = null;
      return;
    }
    const sent = toPicks(this.rows, this.picks);
    return whileFreshAfter(
      CHECK_AFTER_MS,
      () => this.#activity("Checking property merge…", () => propertyMergeCheck(this.#file.repoId, this.#file.path, sent)),
      (check) => {
        this.check = check;
        this.checkError = null;
      },
      (err) => (this.checkError = String(err)),
    );
  }

  /** Takes `choice` for a row, then goes to the next clash without a pick. */
  choose(row: MergeRow, choice: Choice) {
    this.currentId = row.id;
    this.picks.set(row.id, choice);
    if (row.source === "clash") {
      const at = this.rows.indexOf(row);
      const open = (r: MergeRow) => r.source === "clash" && matches(r, this.filter) && !this.picks.has(r.id);
      const next = this.rows.find((r, i) => i > at && open(r)) ?? this.rows.find(open);
      if (next) {
        if (!this.#navigable.includes(next)) {
          this.#clashLimit += CLASH_STEP;
        }
        this.currentId = next.id;
      } else {
        this.currentId = row.id;
      }
    }
  }

  /** Every clash to one side; one-sided changes keep their own. */
  pickAll(side: "yours" | "theirs") {
    for (const row of this.rows) {
      if (row.source === "clash") {
        this.picks.set(row.id, side);
      }
    }
  }

  /** Goes `step` rows down (up when negative); tells the row it is on. */
  move(step: number): string | null {
    const rows = this.#navigable;
    if (rows.length > 0) {
      const at = this.current ? rows.indexOf(this.current) : -1;
      this.currentId = rows[Math.max(0, Math.min(rows.length - 1, at + step))].id;
    }
    return this.currentId;
  }

  showMoreOneSided() {
    this.#oneSidedLimit *= 2;
  }

  showMoreClashes() {
    this.#clashLimit += CLASH_STEP;
  }

  startEdit(row: MergeRow) {
    this.currentId = row.id;
    const choice = this.choiceOf(row);
    const raw = choice === "theirs" ? row.theirsRaw : row.yoursRaw;
    const value = typeof choice === "object" && choice ? choice.custom : (raw ?? "").trim();
    this.editing = { id: row.id, opened: value, value };
  }

  commitEdit() {
    if (this.editing) {
      this.picks.set(this.editing.id, { custom: this.editing.value });
      this.editing = null;
    }
  }

  /** Clicking away keeps what was typed; an untouched box only closes. */
  leaveEdit() {
    if (this.editing && this.editing.value !== this.editing.opened) {
      this.commitEdit();
    } else {
      this.editing = null;
    }
  }

  build() {
    if (this.merge) {
      void this.draft.build(this.picks);
    }
  }

  toggleResult() {
    this.resultOpen = !this.resultOpen;
    if (this.resultOpen) {
      setModelShading("changes");
      if (!this.draft.built || this.since > 0) {
        this.build();
      }
    }
  }
}
