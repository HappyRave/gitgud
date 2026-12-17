import { warmTextures } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { supportsBc } from "./gpuFormats";
import type { ModelSide } from "./open";
import { warmSceneInfo } from "./sceneInfo";
import { toVersion } from "./source";

/**
 * Gets a big scene or prefab ready while its "Open in 3D" card shows: each side's
 * scene info, then the textures its materials use, prepared as the 3D view will ask.
 * One warm-up for all sides, since a newer one stops the one under way.
 */
export async function warmScene(repoId: number, path: string, sides: ModelSide[], bust: number) {
  const infos = await Promise.allSettled(sides.map((side) => warmSceneInfo(repoId, side.path ?? path, toVersion(side.at), bust)));
  if (prefs.textureMax <= 0) {
    return;
  }
  const warm = sides.flatMap((side, i) => {
    const info = infos[i];
    // A side that can't load is asked again on opening, which shows why.
    if (info.status === "rejected") {
      return [];
    }
    const paths = [...new Set(info.value.materials.flatMap((m) => [m.baseMap, m.normalMap]).filter((p): p is string => !!p))];
    return paths.length > 0 ? [{ version: toVersion(side.at), paths }] : [];
  });
  if (warm.length > 0) {
    await warmTextures(repoId, warm, prefs.textureMax, supportsBc()).catch((e) => console.error("Texture warm-up failed", e));
  }
}
