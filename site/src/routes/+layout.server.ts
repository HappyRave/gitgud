import process from "node:process";
import { fetchReleases } from "$lib/release";

export const prerender = true;
export const trailingSlash = "always";

export async function load({ fetch }) {
  const [latest] = await fetchReleases(fetch, process.env.GITHUB_TOKEN);
  return { latest };
}
