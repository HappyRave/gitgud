import { MOCK_PROPERTY_MERGE, type MockContext, type MockHandlers } from "./mockData";

export function mockMergeHandlers(ctx: MockContext) {
  return {
    predict_rebase: () => ({
      commits: 3,
      behind: 1,
      conflict: { step: 1, shortId: "4592a21", subject: "WIP engine thrust tweak", paths: ["Assets/Scripts/Boat/Engine.cs"] },
    }),
    repo_merge_op: ({ op }) => {
      if (op.kind === "merge") {
        return ctx.opened();
      }
      if (op.kind === "mergeCommit") {
        ctx.merge = null;
        ctx.graphVersion++;
        return ctx.opened();
      }
      if (op.kind === "mergeAbort") {
        ctx.merge = null;
        return ctx.opened();
      }
      if (op.kind === "rebase") {
        ctx.rebaseState = {
          branch: "feature/stack",
          onto: "master",
          step: 1,
          total: 3,
          subject: "WIP engine thrust tweak",
          conflicts: [{ path: "Assets/Scripts/Boat/Engine.cs", kind: "code", lfs: false, resolved: false }],
          editing: false,
        };
        return ctx.opened();
      }
      if (op.kind === "rebaseStep") {
        ctx.rebaseState = null;
        return ctx.opened();
      }
      return ctx.opened();
    },
    history_plan: () => ctx.plan,
    plan_preview: ({ onto, steps }) => {
      const kept = steps.filter((s) => s.action !== "drop" && s.action !== "squash" && s.action !== "fixup");
      ctx.ghosts = kept.map((s) => {
        const c = ctx.plan.commits.find((p) => p.id === s.id)!;
        const tags = [s.action === "reword" && s.message ? "reworded" : "", onto !== ctx.plan.base && c.shortId === "4592a21" ? "⚠ conflict" : ""];
        return { subject: (s.message ?? c.subject).split("\n")[0], tag: tags.filter(Boolean).join(", ") };
      });
      let n = 0;
      return {
        prediction: {
          steps: steps.map((s) => {
            if (s.action === "drop") {
              return { id: s.id, step: null, outcome: { kind: "dropped" as const } };
            }
            n++;
            const conflict = onto !== ctx.plan.base && s.id.startsWith("4592a21");
            return { id: s.id, step: steps.filter((t) => t.action !== "drop").length - n + 1, outcome: conflict ? { kind: "conflict" as const, paths: ["Assets/Scripts/Boat/Engine.cs"], tree: "t" } : { kind: "clean" as const } };
          }),
          before: steps.length,
          after: kept.length,
          changed: onto !== ctx.plan.base ? null : steps.some((s) => s.action === "drop") ? 2 : 0,
        },
        rows: ctx.previewRows().length,
      };
    },
    preview_rows: ({ start, count }) => ctx.previewRows().slice(start, start + count),
    plan_preview_end: () => null,
    predicted_file: () => "public float thrust;\n<<<<<<< master\n    var thrust = torque.Lookup(rpm);\n=======\n    var thrust = power.Evaluate(rpm) * horsePower;\n>>>>>>> 4592a21 (WIP engine thrust tweak)\n}\n",
    history_edit: () => ctx.opened(),
    predict_conflicts: ({ op }) =>
      op.kind === "merge" && op.branch.includes("theirs")
        ? ["Assets/Scripts/Boat/Engine.cs", "Assets/Prefabs/ReplayCameras.prefab"]
        : [],
    conflict_text: ({ path }) => ({
      finalNewline: true,
      chunks: path.endsWith(".prefab")
        ? [
            { kind: "same", lines: ["--- !u!4 &571479311832868573", "Transform:", "  m_GameObject: {fileID: 2671655050577180351}"] },
            { kind: "conflict", yours: ["  m_LocalPosition: {x: 1.0, y: 38.868496, z: 72.38463}"], base: ["  m_LocalPosition: {x: 4.409273, y: 38.868496, z: 72.38463}"], theirs: ["  m_LocalPosition: {x: 2.0, y: 38.868496, z: 72.38463}"] },
            { kind: "same", lines: ["  m_LocalScale: {x: 1, y: 1, z: 1}"] },
          ]
        : [
            { kind: "same", lines: ["using UnityEngine;", "using Unity.Collections;", "using Unity.Mathematics;", "using WaterSystem;"] },
            { kind: "conflict", yours: ["// ours: engine uses power curve"], base: [], theirs: ["// theirs: engine uses torque table"] },
            { kind: "same", lines: ["", "namespace BoatAttack", "{", "    public class Engine : MonoBehaviour", "    {", "        public float horsePower = 18f;", "        public AnimationCurve torqueCurve;", "        public float steeringTorque = 5f;", "        public float idleRpm = 900f;", "        public float maxRpm = 6200f;", "        private Rigidbody rb;"] },
            { kind: "conflict", yours: ["        var thrust = power.Evaluate(rpm) * horsePower;"], base: ["        var thrust = horsePower;"], theirs: ["        var thrust = torque.Lookup(rpm) * gearRatio;", "        thrust *= efficiency;"] },
            { kind: "same", lines: ["        rb.AddForce(transform.forward * thrust);", "    }", "}"] },
          ],
    }),
    conflict_sides: ({ path }) => ({
      key: path,
      yours: { size: 2_034_112, lfs: true, oid: "a".repeat(64), hydrated: true },
      theirs: { size: 2_076_180, lfs: true, oid: "b".repeat(64), hydrated: true },
    }),
    resolve_conflict: ({ path, how }) =>
      how.kind === "with"
        ? ctx.resolve(path, how.how)
        : how.kind === "side"
          ? ctx.resolve(path, `keep ${how.side}`)
          : ctx.resolve(path, "merged by property"),
    unity_remerge_conflicts: () => ctx.opened(),
    unity_setup_and_remerge: () => ({
      opened: ctx.opened(),
      unity: {
        isUnity: true,
        projectRoot: ctx.opened().root,
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: true,
        smartMergeToolPath: "C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe"],
      },
    }),
    unity_confirm_verify: () => ctx.opened(),
    property_merge_offer: ({ path }) =>
      path.endsWith("level_Island.unity")
        ? { kind: "ready", yours: 4, theirs: 4, clashes: 3, objects: 2 }
        : { kind: "unavailable", reason: "it isn't a Unity YAML file" },
    property_merge: ({ path }) => ({ path, ...MOCK_PROPERTY_MERGE }),
    property_merge_validate: () => ({ unresolved: 0, issues: [] }),
    unity_post_merge_check: () => [],
  } satisfies MockHandlers;
}
