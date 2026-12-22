import type { MockHandlers } from "./mockData";

export function mockViewerHandlers() {
  return {
    file_stamp: () => "same",
    unity_diff: ({ target, path }) => {
      if (target.kind === "compare") {
        throw "not in the mock";
      }
      if (target.kind === "commit") {
        return {
          path,
          addedObjects: 0,
          removedObjects: 0,
          modifiedProperties: 1,
          objects: [
            {
              fileId: "1140002",
              objectPath: "Boat",
              component: "BoatController.cs",
              kind: "modified",
              properties: [
                {
                  property: "maxSpeed",
                  before: "12",
                  after: "14",
                  beforeDisplay: "12",
                  afterDisplay: "14",
                },
              ],
            },
          ],
        };
      }
      return {
        path,
        addedObjects: 0,
        removedObjects: 0,
        modifiedProperties: 2,
        objects: [
          {
            fileId: "400001",
            objectPath: "Boat / Hull",
            component: "Transform",
            kind: "modified",
            properties: [
              {
                property: "m_LocalPosition",
                before: "{x: 0, y: 0, z: 0}",
                after: "{x: 0, y: 1.5, z: 0}",
                beforeDisplay: "{x: 0, y: 0, z: 0}",
                afterDisplay: "{x: 0, y: 1.5, z: 0}",
              },
            ],
          },
          {
            fileId: "1140002",
            objectPath: "Boat",
            component: "BoatController.cs",
            kind: "modified",
            properties: [
              {
                property: "maxSpeed",
                before: "14",
                after: "18",
                beforeDisplay: "14",
                afterDisplay: "18",
              },
            ],
          },
        ],
      };
    },
    warm_textures: () => null,
    model_info: () => ({ kind: "fbx", key: null, materials: [], remaps: {}, scale: 1, scene: null, fromDisk: 0 }),
    unity_asset_info: () => ({ binary: false, classId: 1, size: 0, objects: 1 }),
    open_version: ({ path }) => path,
    font_info: () => ({
      format: "TrueType",
      faces: 1,
      family: null,
      style: null,
      version: null,
      weight: 400,
      italic: false,
      unitsPerEm: 1000,
      ascender: 800,
      descender: -200,
      lineGap: 0,
      xHeight: null,
      capHeight: null,
      glyphCount: 0,
      axes: [],
      codepoints: [],
      outlines: [],
    }),
    material_view: ({ path }) => ({
      material: {
        name: path,
        path,
        shader: "Standard",
        approximated: false,
        unlit: false,
        transparent: false,
        color: [1, 1, 1, 1],
        baseMap: null,
        normalMap: null,
        baseMapKey: null,
        normalMapKey: null,
        tiling: [1, 1],
        offset: [0, 0],
        metallic: 0,
        smoothness: 0.5,
        missing: false,
        textures: [],
        baseProperty: null,
        baseCandidates: [],
      },
      properties: [],
      keywords: [],
      renderQueue: null,
    }),
    audio_info: () => ({
      format: "WAV",
      codec: "pcm",
      sampleRate: 44100,
      channels: 2,
      bitsPerSample: 16,
      frames: 0,
      duration: 0,
      peakDbfs: null,
      loudnessLufs: null,
      peaks: [],
    }),
    data_tables: () => ({ kind: "CSV", compared: false, tables: [] }),
    video_info: () => ({
      codec: "h264",
      width: 1280,
      height: 720,
      duration: 0,
      fps: 30,
      frames: 0,
      bitrate: null,
      audioCodec: null,
    }),
    sprite_sheet: () => ({ mode: "none", before: null, after: [], changes: [] }),
    clip_curves: ({ path }) => ({
      name: path,
      duration: 0,
      looping: false,
      sampleRate: 60,
      tracks: [],
      flipbooks: [],
      keysBefore: null,
      keysAfter: 0,
      beforeError: null,
    }),
    asset_users: () => [],
  } satisfies MockHandlers;
}
