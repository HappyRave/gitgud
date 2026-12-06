import {
  AnimationClip,
  Bone,
  BoxGeometry,
  BufferAttribute,
  DirectionalLight,
  Group,
  Matrix4,
  Mesh,
  MeshPhongMaterial,
  NumberKeyframeTrack,
  Object3D,
  RepeatWrapping,
  Skeleton,
  SkinnedMesh,
  SRGBColorSpace,
  Texture,
  Vector2,
} from "three";
import { describe, expect, it, vi } from "vitest";
import { packScene, type TextureRecord, unpackScene } from "./packScene";

function skinnedModel() {
  const root = new Group();
  root.name = "Crab";
  root.scale.setScalar(0.01);
  root.userData.unitScaleFactor = 1;

  const hip = new Bone();
  hip.name = "Hip";
  const claw = new Bone();
  claw.name = "Claw";
  claw.position.set(0, 2, 0);
  hip.add(claw);
  root.add(hip);

  const geometry = new BoxGeometry(1, 1, 1);
  const count = geometry.getAttribute("position").count;
  geometry.setAttribute("skinIndex", new BufferAttribute(new Uint16Array(count * 4).fill(1), 4));
  geometry.setAttribute("skinWeight", new BufferAttribute(new Float32Array(count * 4).fill(0.25), 4));
  geometry.morphAttributes.position = [new BufferAttribute(new Float32Array(count * 3).fill(0.5), 3)];

  const map = new Texture();
  map.wrapS = RepeatWrapping;
  map.repeat.set(2, 3);
  map.colorSpace = SRGBColorSpace;
  const bump = new Texture();
  bump.flipY = false;
  const material = new MeshPhongMaterial({ name: "Shell", color: 0xff8800, shininess: 12, map, normalMap: bump });
  material.normalScale = new Vector2(2, 2);
  material.alphaTest = 0.5;

  const body = new SkinnedMesh(geometry, material);
  body.name = "Body";
  body.morphTargetDictionary = { open: 0 };
  body.morphTargetInfluences = [0.75];
  root.add(body);
  root.updateMatrixWorld(true);
  body.bind(new Skeleton([hip, claw]), new Matrix4().makeTranslation(1, 0, 0));

  const sun = new DirectionalLight(0xffeedd, 3);
  sun.name = "Sun";
  const aim = new Object3D();
  aim.name = "Aim";
  sun.add(aim);
  sun.target = aim;
  root.add(sun);

  const records = new Map<Texture, TextureRecord>([
    [map, { ref: "Shell_D.png" }],
    [bump, { embedded: { bytes: new Uint8Array([1, 2, 3]).buffer, type: "image/png" } }],
  ]);
  const clip = new AnimationClip("Snap", 1, [new NumberKeyframeTrack("Body.morphTargetInfluences[open]", [0, 1], [0, 1])]);
  return { root, records, clip };
}

describe("packScene / unpackScene", () => {
  it("keeps the hierarchy, skinning, morphs, materials, lights and clips through a worker's hand-over", () => {
    const { root, records, clip } = skinnedModel();
    const { packed, transfer } = packScene(root, [clip], (t) => records.get(t) ?? {});
    const moved = structuredClone(packed, { transfer });

    vi.stubGlobal("URL", { ...URL, createObjectURL: () => "blob:embedded", revokeObjectURL: () => {} });
    const loads: [string, boolean][] = [];
    const { root: back, clips, blobs } = unpackScene(moved, (url, flip) => {
      loads.push([url, flip]);
      return new Texture();
    });
    vi.unstubAllGlobals();

    expect(back.name).toBe("Crab");
    expect(back.scale.x).toBeCloseTo(0.01);
    expect(back.userData.unitScaleFactor).toBe(1);

    const body = back.getObjectByName("Body") as SkinnedMesh;
    expect(body.isSkinnedMesh).toBe(true);
    expect(body.skeleton.bones.map((b) => b.name)).toEqual(["Hip", "Claw"]);
    expect(body.skeleton.bones[1]).toBe(back.getObjectByName("Claw"));
    expect(body.bindMatrix.elements[12]).toBe(1);
    expect(body.skeleton.boneInverses[1].elements[13]).toBeCloseTo(-2);
    expect(body.geometry.getAttribute("skinIndex").array.constructor.name).toBe("Uint16Array");
    expect(body.geometry.morphAttributes.position).toHaveLength(1);
    expect(body.morphTargetDictionary).toEqual({ open: 0 });
    expect(body.morphTargetInfluences).toEqual([0.75]);

    const shell = body.material as MeshPhongMaterial;
    expect(shell).toBeInstanceOf(MeshPhongMaterial);
    expect(shell.name).toBe("Shell");
    expect(shell.color.getHex()).toBe(0xff8800);
    expect(shell.shininess).toBe(12);
    expect(shell.alphaTest).toBe(0.5);
    expect(shell.normalScale.toArray()).toEqual([2, 2]);
    expect(shell.map?.repeat.toArray()).toEqual([2, 3]);
    expect(shell.map?.wrapS).toBe(RepeatWrapping);
    expect(shell.map?.colorSpace).toBe(SRGBColorSpace);
    expect(loads).toEqual([
      ["Shell_D.png", true],
      ["blob:embedded", false],
    ]);
    expect(blobs).toEqual(["blob:embedded"]);

    const sun = back.getObjectByName("Sun") as DirectionalLight;
    expect(sun.isDirectionalLight).toBe(true);
    expect(sun.intensity).toBe(3);
    expect(sun.color.getHex()).toBe(0xffeedd);
    expect(sun.target).toBe(back.getObjectByName("Aim"));

    expect(clips.map((c) => [c.name, c.tracks[0].name])).toEqual([["Snap", "Body.morphTargetInfluences[open]"]]);
  });

  it("shares a geometry and a material used twice", () => {
    const root = new Group();
    const geometry = new BoxGeometry();
    const material = new MeshPhongMaterial();
    root.add(new Mesh(geometry, material), new Mesh(geometry, [material, material]));
    const { packed } = packScene(root, [], () => ({}));
    expect(packed.geometries).toHaveLength(1);
    expect(packed.materials).toHaveLength(1);

    const { root: back } = unpackScene(packed, () => new Texture());
    const [a, b] = back.children as Mesh[];
    expect(a.geometry).toBe(b.geometry);
    expect((b.material as MeshPhongMaterial[])[0]).toBe(a.material);
  });

  it("ignores read-only properties when unpacking props", () => {
    const root = new Group();
    root.add(new Mesh(new BoxGeometry(), new MeshPhongMaterial()));
    const { packed } = packScene(root, [], () => ({}));
    packed.nodes[1].props = { id: 999 };
    const { root: back } = unpackScene(packed, () => new Texture());
    expect(back.children).toHaveLength(1);
  });
});
