import type { HostRepos, RemoteRepo, RepoHost } from "$lib/api";

export interface ListedRepo extends RemoteRepo {
  host: RepoHost;
}

/** Text typed to search the list rather than a URL or path to clone. */
export function isQuery(text: string): boolean {
  const t = text.trim();
  return t.length > 0 && !/^([a-z][\w+.-]*:\/\/|[\w.-]+@|[a-z]:[\\/]|[\\/.~])/i.test(t);
}

/** Every listed repo, newest first, keeping those whose name or description has each word of `query`. */
export function matching(hosts: HostRepos[], query: string): ListedRepo[] {
  const words = isQuery(query) ? query.toLowerCase().split(/\s+/).filter(Boolean) : [];
  return hosts
    .flatMap((h) => h.repos.map((r) => ({ ...r, host: h.host })))
    .filter((r) => {
      const text = `${r.fullName} ${r.description}`.toLowerCase();
      return words.every((w) => text.includes(w));
    })
    .sort((a, b) => (a.updated < b.updated ? 1 : a.updated > b.updated ? -1 : 0));
}

/** Seconds since the epoch of an ISO date, 0 when missing. */
export function epoch(iso: string): number {
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? 0 : ms / 1000;
}
