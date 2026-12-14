export interface Version {
  major: number;
  minor: number;
  patch: number;
  /** N of `X.Y.Z-dev.N`; null for a release. */
  dev: number | null;
}

const PATTERN = /^(\d+)\.(\d+)\.(\d+)(?:-dev\.(\d+))?$/;

export function parse(text: string): Version {
  const m = PATTERN.exec(text.trim());
  if (!m) {
    throw new Error(`not a gitgud version: '${text}' (expected 1.2.3 or 1.2.3-dev.45)`);
  }
  return { major: +m[1], minor: +m[2], patch: +m[3], dev: m[4] === undefined ? null : +m[4] };
}

export function isVersion(text: string): boolean {
  return PATTERN.test(text.trim());
}

export function isDev(text: string): boolean {
  return parse(text).dev !== null;
}

export function format(v: Version): string {
  const base = `${v.major}.${v.minor}.${v.patch}`;
  return v.dev === null ? base : `${base}-dev.${v.dev}`;
}

/** Semver order: a dev build sorts below the release of the same X.Y.Z. */
export function compare(a: string, b: string): number {
  const x = parse(a);
  const y = parse(b);
  for (const k of ["major", "minor", "patch"] as const) {
    if (x[k] !== y[k]) {
      return x[k] - y[k];
    }
  }
  if (x.dev === y.dev) {
    return 0;
  }
  if (x.dev === null) {
    return 1;
  }
  if (y.dev === null) {
    return -1;
  }
  return x.dev - y.dev;
}

export function newest(versions: readonly string[]): string | null {
  return versions.reduce<string | null>((best, v) => (best === null || compare(v, best) > 0 ? v : best), null);
}

/**
 * The version of a dev build made from a commit `count` commits deep. Its X.Y.Z is the version files'
 * one while that isn't released yet (a release is being prepared), else the newest release's patch + 1,
 * so a dev build always sorts above every published release and below the next one.
 */
export function devVersion(fileVersion: string, releases: readonly string[], count: number): string {
  if (!Number.isInteger(count) || count < 1) {
    throw new Error(`commit count must be a positive integer, got ${count}`);
  }
  const file = parse(fileVersion);
  if (file.dev !== null) {
    throw new Error(`the version files hold a dev version (${fileVersion}); they only ever hold releases`);
  }
  const released = releases.filter((r) => !isDev(r));
  const top = newest(released);
  let base = file;
  if (released.includes(fileVersion) || (top !== null && compare(fileVersion, top) <= 0)) {
    const t = parse(top ?? fileVersion);
    base = { ...t, patch: t.patch + 1 };
  }
  return format({ ...base, dev: count });
}
