import process from "node:process";
import { fetchAll } from "$lib/release";

export const prerender = true;
export const trailingSlash = "always";

export async function load({ fetch }) {
  const { releases } = await fetchAll(fetch, process.env.GITHUB_TOKEN);
  return { latest: releases[0] };
}
