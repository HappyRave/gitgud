import { test } from "node:test";
import { join } from "node:path";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";
import { box, UNITY_HEADER } from "./unity.ts";

const WAIT = { timeout: 15_000 };

const b64 = (values: number[]) => Buffer.from(new Float32Array(values).buffer).toString("base64");

function gltf(x: number): string {
  return JSON.stringify({
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [{ name: "Tri", mesh: 0, translation: [x, 0, 0] }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
    buffers: [{ byteLength: 36, uri: `data:application/octet-stream;base64,${b64([0, 0, 0, 1, 0, 0, 0, 1, 0])}` }],
    bufferViews: [{ buffer: 0, byteLength: 36 }],
    accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] }],
  });
}

const prefab = (x: number) => `${[...UNITY_HEADER, ...box(1, "Box", x, 0)].join("\n")}\n`;

test("3D preview: glTF and prefab, compare modes, Changes legend", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo
    .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 6000.0.12f1\n")
    .write("Assets/boat.gltf", gltf(0))
    .write("Assets/Box.prefab", prefab(0))
    .commitAll("models");
  repo.write("Assets/boat.gltf", gltf(1)).write("Assets/Box.prefab", prefab(2));

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  const changes = page.getByRole("list", { name: "Changes" });
  await changes.waitFor(WAIT);

  await changes.getByRole("button", { name: "Assets/boat.gltf", exact: true }).click();
  const gl = page.getByRole("application", { name: "3D preview of Assets/boat.gltf" });
  // The counts stand beside the file's name.
  await page.locator(".fbar").getByText("1 object · 1 triangle").waitFor(WAIT);
  await gl.getByText("On disk").waitFor(WAIT);
  await gl.getByRole("radio", { name: "Changes" }).click();
  await gl.getByRole("button", { name: /Tri.*moved 1\.00 m/ }).waitFor(WAIT);
  await gl.getByRole("radio", { name: "Swipe" }).click();
  await gl.getByRole("button", { name: "Drag to swipe" }).waitFor(WAIT);
  await gl.screenshot({ path: join("e2e", "out", "model-gltf.png") });

  await changes.getByRole("button", { name: "Assets/Box.prefab", exact: true }).click();
  const pf = page.getByRole("application", { name: "3D preview of Assets/Box.prefab" });
  await page.locator(".fbar").getByText("1 object · 12 triangles").waitFor(WAIT);
  await pf.getByRole("button", { name: /Box.*moved 2\.00 m/ }).waitFor(WAIT);
  await pf.getByRole("radio", { name: "Onion" }).click();
  await pf.screenshot({ path: join("e2e", "out", "model-prefab.png") });
});
