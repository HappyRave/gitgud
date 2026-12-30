import { type AnimationClip, LoadingManager, type Object3D, Texture } from "three";
import { type PackedScene, packScene, type TextureRecord } from "./packScene";

/** Standalone model files parsed whole (materials, skinning, clips) off the main thread. */
export type SceneFormat = "fbx" | "obj" | "gltf" | "glb";

/** Stands for the ref in a `refUrl` template, so a worker can name a model's files without the function. */
export const REF_MARK = "gitgudref0";

/**
 * Records the textures a loader asks for instead of loading them (images need a DOM): a
 * file name to load on the main thread, or an embedded image's bytes, read before the
 * loader drops its blob URL.
 */
class TextureRecorder {
  path = "";
  crossOrigin = "anonymous";
  readonly reading: Promise<void>[] = [];
  /** By the number in a texture's `userData.recorded`: a number survives glTF's texture clones, bytes don't. */
  readonly records: TextureRecord[] = [];

  setPath(path: string) {
    this.path = path;
    return this;
  }

  setCrossOrigin(crossOrigin: string) {
    this.crossOrigin = crossOrigin;
    return this;
  }

  setRequestHeader() {
    return this;
  }

  load(url: string | undefined, onLoad?: (t: Texture) => void, _onProgress?: unknown, onError?: (e: unknown) => void): Texture {
    const texture = new Texture();
    const record: TextureRecord = {};
    texture.userData.recorded = this.records.push(record) - 1;
    if (url?.startsWith("blob:")) {
      this.reading.push(
        fetch(url)
          .then((r) => r.blob())
          .then(async (blob) => {
            record.embedded = { bytes: await blob.arrayBuffer(), type: blob.type };
            onLoad?.(texture);
          })
          .catch((e: unknown) => {
            // The model still shows, without this image.
            console.error(`embedded image ${url}:`, e);
            onError?.(e);
          })
          .finally(() => URL.revokeObjectURL(url)),
      );
    } else {
      if (url) {
        record.ref = url;
      }
      queueMicrotask(() => onLoad?.(texture));
    }
    return texture;
  }
}

/**
 * Parses a model file the way `loadModel` shows it and packs it for the main thread.
 * `refTemplate` is the model's `refUrl` of `REF_MARK`: how a glTF's own files are fetched here.
 */
export async function readScene(
  bytes: ArrayBuffer,
  format: SceneFormat,
  refTemplate: string,
): Promise<{ packed: PackedScene; transfer: ArrayBuffer[] }> {
  const recorder = new TextureRecorder();
  const manager = new LoadingManager();
  manager.setURLModifier((u) => (/^(data:|blob:|https?:|gitgud:)/.test(u) ? u : refTemplate.replace(REF_MARK, encodeURIComponent(u))));
  manager.addHandler(/./, recorder as never);
  let root!: Object3D;
  let clips: AnimationClip[] = [];
  let createdBlobs: string[] = [];
  try {
    switch (format) {
      case "fbx": {
        const { FBXLoader } = await import("three/examples/jsm/loaders/FBXLoader.js");
        const loader = new FBXLoader(manager) as InstanceType<typeof FBXLoader> & {
          textureLoader: TextureRecorder;
          _createdBlobs?: string[];
        };
        loader.textureLoader = recorder;
        let group: Awaited<ReturnType<typeof loader.parse>>;
        try {
          group = loader.parse(bytes, "");
        } finally {
          createdBlobs = loader._createdBlobs ?? [];
        }
        const units = (group.userData.unitScaleFactor as number | undefined) ?? 1;
        group.scale.multiplyScalar(units / 100);
        root = group;
        clips = group.animations;
        break;
      }
      case "obj": {
        const { OBJLoader } = await import("three/examples/jsm/loaders/OBJLoader.js");
        root = new OBJLoader(manager).parse(new TextDecoder().decode(bytes));
        break;
      }
      case "gltf":
      case "glb": {
        const { GLTFLoader } = await import("three/examples/jsm/loaders/GLTFLoader.js");
        const data = format === "gltf" ? new TextDecoder().decode(bytes) : bytes;
        // Images inside the buffer skip the manager's handlers: the parser's own loader records them too.
        const loader = new GLTFLoader(manager).register((parser) => {
          (parser as unknown as { textureLoader: TextureRecorder }).textureLoader = recorder;
          return { name: "gitgud_texture_records" };
        });
        const gltf = await loader.parseAsync(data, "");
        root = gltf.scene;
        clips = gltf.animations;
        break;
      }
    }
    await Promise.all(recorder.reading);
    return packScene(root, clips, (t) => recorder.records[t.userData.recorded as number] ?? {});
  } finally {
    for (const url of createdBlobs) {
      URL.revokeObjectURL(url);
    }
  }
}
