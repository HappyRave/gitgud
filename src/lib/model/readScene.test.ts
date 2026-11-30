import { describe, expect, it } from "vitest";
import { readScene, REF_MARK } from "./readScene";

/** A triangle with a Phong material whose diffuse texture is a file next to the model. */
const fbx = `; FBX 7.3.0 project file
FBXHeaderExtension:  {
	FBXHeaderVersion: 1003
	FBXVersion: 7300
}
Objects:  {
	Geometry: 100, "Geometry::Tri", "Mesh" {
		Vertices: *9 {
			a: 0,0,0,1,0,0,0,1,0
		}
		PolygonVertexIndex: *3 {
			a: 0,1,-3
		}
	}
	Model: 300, "Model::Tri", "Mesh" {
		Version: 232
	}
	Material: 600, "Material::Hull", "" {
		ShadingModel: "phong"
		Properties70:  {
			P: "DiffuseColor", "Color", "", "A",0.5,0.25,1
		}
	}
	Texture: 700, "Texture::HullTex", "" {
		FileName: "C:\\\\Art\\\\Hull_D.png"
		RelativeFilename: "Hull_D.png"
	}
	Video: 800, "Video::HullTex", "Clip" {
		RelativeFilename: "..\\\\textures\\\\Hull_D.png"
	}
}
Connections:  {
	C: "OO",300,0
	C: "OO",100,300
	C: "OO",600,300
	C: "OP",700,600, "DiffuseColor"
	C: "OO",800,700
}
`;

const b64 = (bytes: number[]) => Buffer.from(new Uint8Array(bytes)).toString("base64");
const f32 = (values: number[]) => [...new Uint8Array(new Float32Array(values).buffer)];

/** One triangle whose base colour image sits inside the file's buffer (as a GLB carries it). */
function gltfWithImage() {
  const positions = f32([0, 0, 0, 1, 0, 0, 0, 1, 0]);
  const png = [0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4];
  const buffer = [...positions, ...png];
  return JSON.stringify({
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [{ name: "Tri", mesh: 0 }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }],
    materials: [{ name: "Hull", pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
    textures: [{ source: 0 }],
    images: [{ bufferView: 1, mimeType: "image/png" }],
    buffers: [{ byteLength: buffer.length, uri: `data:application/octet-stream;base64,${b64(buffer)}` }],
    bufferViews: [
      { buffer: 0, byteLength: positions.length },
      { buffer: 0, byteOffset: positions.length, byteLength: png.length },
    ],
    accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] }],
  });
}

describe("readScene", () => {
  it("parses an FBX with its materials, naming its texture files for the main thread", async () => {
    const { packed } = await readScene(new TextEncoder().encode(fbx).buffer, "fbx", `ref://${REF_MARK}`);
    const tri = packed.nodes.find((n) => n.name === "Tri");
    expect(tri?.type).toBe("Mesh");
    const material = packed.materials[tri!.materials![0]];
    expect(material.type).toBe("MeshPhongMaterial");
    expect(material.props.name).toBe("Hull");
    expect(material.maps.map).toMatchObject({ ref: "Hull_D.png", embedded: null, flipY: true });
    // The file's centimetres become metres.
    expect(packed.nodes[0].scale).toEqual([0.01, 0.01, 0.01]);
  });

  it("parses a glTF whose image is in its buffer, keeping the bytes and glTF's orientation", async () => {
    const { packed, transfer } = await readScene(new TextEncoder().encode(gltfWithImage()).buffer, "gltf", `ref://${REF_MARK}`);
    const tri = packed.nodes.find((n) => n.name === "Tri");
    const material = packed.materials[tri!.materials![0]];
    expect(material.type).toBe("MeshStandardMaterial");
    const map = material.maps.map;
    expect(map.flipY).toBe(false);
    expect(map.ref).toBeNull();
    expect(map.embedded?.type).toBe("image/png");
    expect([...new Uint8Array(map.embedded!.bytes)]).toEqual([0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4]);
    expect(transfer).toContain(map.embedded!.bytes);
  });
});
