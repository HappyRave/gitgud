export const UNITY_HEADER = ["%YAML 1.1", "%TAG !u! tag:unity3d.com,2011:"];

/** The YAML lines of a root GameObject drawing Unity's built-in cube, using the ids `id` to `id + 3`. */
export function box(id: number, name: string, x: number, z: number): string[] {
  return [
    `--- !u!1 &${id}`,
    "GameObject:",
    `  m_Name: ${name}`,
    "  m_IsActive: 1",
    "  m_Component:",
    `  - component: {fileID: ${id + 1}}`,
    `  - component: {fileID: ${id + 2}}`,
    `  - component: {fileID: ${id + 3}}`,
    `--- !u!4 &${id + 1}`,
    "Transform:",
    `  m_GameObject: {fileID: ${id}}`,
    "  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}",
    `  m_LocalPosition: {x: ${x}, y: 0, z: ${z}}`,
    "  m_LocalScale: {x: 1, y: 1, z: 1}",
    "  m_Father: {fileID: 0}",
    `--- !u!33 &${id + 2}`,
    "MeshFilter:",
    `  m_GameObject: {fileID: ${id}}`,
    "  m_Mesh: {fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}",
    `--- !u!23 &${id + 3}`,
    "MeshRenderer:",
    `  m_GameObject: {fileID: ${id}}`,
    "  m_Materials:",
    "  - {fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}",
  ];
}
