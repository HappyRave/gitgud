import { prefs } from "$lib/prefs.svelte";
import { supportsBc } from "./runtime";

/**
 * `url` of a texture for a 3D preview, asking the backend to shrink it per the setting,
 * and, when `compressed`, to GPU-compress it when the GPU takes that (only our own
 * loader reads the DDS that comes back, not three's loaders).
 */
export function previewTexture(url: string, compressed = true): string {
  if (!prefs.textureMax) {
    return url;
  }
  return `${url}&max=${prefs.textureMax}${compressed && supportsBc() ? "&gpu=bc" : ""}`;
}
