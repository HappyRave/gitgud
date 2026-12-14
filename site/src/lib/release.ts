export const REPO = "HappyRave/gitgud";
export const REPO_URL = `https://github.com/${REPO}`;

export type Release = {
  tag: string;
  name: string;
  date: string;
  url: string;
  body: string;
  installer: string | null;
  portable: string | null;
};

type GhAsset = { name: string; browser_download_url: string };
type GhRelease = {
  tag_name: string;
  name: string | null;
  published_at: string | null;
  html_url: string;
  body: string | null;
  draft: boolean;
  prerelease: boolean;
  assets: GhAsset[];
};

const assetUrl = (assets: GhAsset[], test: (name: string) => boolean) => assets.find((a) => test(a.name))?.browser_download_url ?? null;

/** Published releases (or, `prerelease`, the dev builds), newest first, as the site needs them. */
export function parseReleases(json: unknown, prerelease = false): Release[] {
  if (!Array.isArray(json)) {
    throw new Error(`GitHub releases: expected a list, got ${typeof json}`);
  }
  return (json as GhRelease[])
    .filter((r) => !r.draft && r.prerelease === prerelease && r.published_at)
    .map((r) => ({
      tag: r.tag_name,
      name: r.name?.trim() || r.tag_name,
      date: r.published_at!,
      url: r.html_url,
      body: r.body ?? "",
      installer: assetUrl(r.assets, (n) => n.endsWith("-setup.exe")),
      portable: assetUrl(r.assets, (n) => n.endsWith("-portable.zip")),
    }))
    .sort((a, b) => b.date.localeCompare(a.date));
}

/** The first plain paragraph of the notes, on one line without markdown emphasis. */
export function summary(body: string): string {
  const para = body
    .trim()
    .split(/\r?\n\s*\r?\n/)
    .find((p) => !/^\s*[#|>-]/.test(p));
  return para?.replace(/\*\*|`/g, "").replace(/\s+/g, " ").trim() ?? "";
}

const DROPPED = /^##\s+(downloads|verification)\b/i;

/** The notes without their title and the Downloads / Verification sections the page shows otherwise. */
export function notes(body: string): string {
  const out: string[] = [];
  let skipping = false;
  for (const line of body.split(/\r?\n/)) {
    if (/^#\s/.test(line)) {
      continue;
    }

    if (/^##\s/.test(line)) {
      skipping = DROPPED.test(line);
    }

    if (!skipping) {
      out.push(line);
    }
  }

  return out.join("\n").trim();
}

export function formatDate(iso: string): string {
  return new Date(iso).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
}

/** Reads the releases and dev builds from the GitHub API; fails the build when it can't. */
export async function fetchAll(fetcher: typeof fetch, token?: string): Promise<{ releases: Release[]; dev: Release[] }> {
  const res = await fetcher(`https://api.github.com/repos/${REPO}/releases?per_page=100`, {
    headers: { accept: "application/vnd.github+json", ...(token ? { authorization: `Bearer ${token}` } : {}) },
  });
  if (!res.ok) {
    throw new Error(`GitHub releases: HTTP ${res.status} ${await res.text()}`);
  }
  const json: unknown = await res.json();
  const releases = parseReleases(json);
  if (releases.length === 0) {
    throw new Error("GitHub releases: no published release");
  }
  return { releases, dev: parseReleases(json, true).filter((r) => /-dev\.\d+$/.test(r.tag)) };
}

export async function fetchReleases(fetcher: typeof fetch, token?: string): Promise<Release[]> {
  return (await fetchAll(fetcher, token)).releases;
}
