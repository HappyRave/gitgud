import { marked } from "marked";
import process from "node:process";
import { fetchReleases, notes, summary } from "$lib/release";

export async function load({ fetch }) {
  const releases = await fetchReleases(fetch, process.env.GITHUB_TOKEN);
  return {
    releases: releases.map((r) => ({ ...r, summary: summary(r.body), html: marked.parse(notes(r.body), { async: false }) })),
  };
}
