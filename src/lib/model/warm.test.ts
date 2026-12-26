import { afterEach, describe, expect, it } from "vitest";
import type { ModelInfo, ModelMaterial } from "$lib/api";
import { prefs, setTextureMax, TEXTURE_MAX_DEFAULT } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { warmScene } from "./warm";

afterEach(() => setTextureMax(TEXTURE_MAX_DEFAULT));

const mat = (baseMap: string | null, normalMap: string | null) => ({ baseMap, normalMap }) as ModelMaterial;
const scene = (materials: ModelMaterial[]): ModelInfo => ({ kind: "prefab", key: null, materials, remaps: {}, scale: 1, scene: null, fromDisk: 0 });

describe("warmScene", () => {
  it("asks for each side's scene info, then for the textures its materials use", async () => {
    const calls = mockCommands({
      model_info: () => scene([mat("Art/wall.png", "Art/wall_n.png"), mat("Art/wall.png", null), mat(null, null)]),
      warm_textures: () => null,
    });
    await warmScene(
      4,
      "Scenes/Room.unity",
      [
        { label: "HEAD", at: { at: "head" } },
        { label: "On disk", at: { at: "worktree" } },
      ],
      0,
    );
    expect(calls.filter((c) => c.cmd === "model_info").map((c) => (c.args as { version: unknown }).version)).toEqual(["head", "worktree"]);
    const warmed = calls.filter((c) => c.cmd === "warm_textures").map((c) => c.args);
    const paths = ["Art/wall.png", "Art/wall_n.png"];
    expect(warmed, "one warm-up, since a newer one stops the one under way").toEqual([
      {
        id: 4,
        sides: [
          { version: "head", paths },
          { version: "worktree", paths },
        ],
        max: prefs.textureMax,
        bc: false,
      },
    ]);
  });

  it("warms the sides that load when one can't", async () => {
    const calls = mockCommands({
      model_info: ({ version }) => {
        if (version === "head") {
          throw new Error("gone");
        }
        return scene([mat("Art/wall.png", null)]);
      },
      warm_textures: () => null,
    });
    await warmScene(
      5,
      "Scenes/Hall.unity",
      [
        { label: "HEAD", at: { at: "head" } },
        { label: "On disk", at: { at: "worktree" } },
      ],
      0,
    );
    const warmed = calls.filter((c) => c.cmd === "warm_textures").map((c) => (c.args as { sides: unknown }).sides);
    expect(warmed).toEqual([[{ version: "worktree", paths: ["Art/wall.png"] }]]);
  });

  it("leaves native-size textures alone: those aren't prepared", async () => {
    setTextureMax(0);
    const calls = mockCommands({ model_info: () => scene([mat("Art/wall.png", null)]) });
    await warmScene(6, "Scenes/Room.unity", [{ label: "HEAD", at: { at: "head" } }], 0);
    expect(calls.map((c) => c.cmd)).toEqual(["model_info"]);
    expect(calls.some((c) => c.cmd === "warm_textures")).toBe(false);
  });
});
