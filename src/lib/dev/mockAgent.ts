import type { ChangeStats, Entry, FileStat } from "$lib/api";

const tracked = (path: string, worktree: Entry["worktree"], index: Entry["index"] = null): Entry => ({ path, kind: "tracked", index, worktree });
const untracked = (path: string): Entry => ({ path, kind: "untracked", index: null, worktree: null });

/** New files, each with its `.meta` as Unity writes them. */
function added(dir: string, names: string): Entry[] {
  return names.split(" ").flatMap((n) => [untracked(`${dir}/${n}`), untracked(`${dir}/${n}.meta`)]);
}
const modified = (dir: string, names: string) => names.split(" ").map((n) => tracked(`${dir}/${n}`, "modified"));

/** `/?mock&agent`: the working copy after two agent runs on BoatAttack (R20's lab example). */
export function agentEntries(): Entry[] {
  const s = "Assets/Scripts";
  const entries: Entry[] = [
    ...modified(`${s}/Boat`, "BoatController.cs Engine.cs Rudder.cs BoatAudio.cs AlignToWater.cs InputController.cs"),
    ...added(`${s}/Boat`, "WaveRider.cs"),
    ...modified(`${s}/Boat/Buoyancy`, "BuoyantObject.cs"),
    ...added(`${s}/Boat/Buoyancy`, "WaterQuery.cs VoxelGrid.cs BuoyancyJobs.cs"),
    ...modified(`${s}/Race`, "RaceManager.cs Checkpoint.cs RaceUI.cs"),
    untracked(`${s}/Race/Ghost.meta`),
    ...added(`${s}/Race/Ghost`, "GhostRecorder.cs GhostPlayback.cs GhostData.cs"),
    ...modified(`${s}/AI`, "AiController.cs WaypointGroup.cs"),
    untracked(`${s}/AI/Steering.meta`),
    ...added(`${s}/AI/Steering`, "SteeringSolver.cs AvoidanceProbe.cs"),
    ...modified(`${s}/UI/HUD`, "Speedometer.cs Minimap.cs"),
    tracked(`${s}/Utility/MathExt.cs`, "modified", "modified"),
    tracked(`${s}/Utility/DebugDraw.cs`, "deleted"),
    tracked(`${s}/Utility/DebugDraw.cs.meta`, "deleted"),
    untracked("Assets/Tests.meta"),
    untracked("Assets/Tests/EditMode.meta"),
    ...added("Assets/Tests/EditMode", "EditMode.asmdef EngineTests.cs BuoyancyTests.cs WaterQueryTests.cs LapTimerTests.cs SteeringTests.cs"),
    untracked("Assets/Tests/PlayMode.meta"),
    ...added("Assets/Tests/PlayMode", "PlayMode.asmdef RaceFlowTests.cs GhostTests.cs"),
    untracked("Assets/Art/Models/Buoys.meta"),
    ...added("Assets/Art/Models/Buoys", "Buoy_A.fbx Buoy_B.fbx Buoy_C.fbx"),
    ...modified("Assets/Art/Models/Boats", "Interceptor.fbx Renegade.fbx"),
    ...added("Assets/Art/Textures/Buoys", "Buoy_Albedo.png Buoy_Normal.png"),
    ...modified("Assets/Art/Textures/Environment", "Rock_Albedo.png.meta Sand_Albedo.png.meta Water_Foam.png.meta"),
    ...added("Assets/Art/Materials", "Buoy.mat"),
    ...added("Assets/Prefabs/Buoys", "Buoy_A.prefab Buoy_B.prefab Buoy_C.prefab"),
    ...modified("Assets/Prefabs/Boats", "Interceptor.prefab Renegade.prefab"),
    ...modified("Assets/Scenes", "Island.unity MainMenu.unity"),
    ...modified("Assets/Shaders/Water", "Water.shader WaterCommon.hlsl WaterInput.hlsl GerstnerWaves.hlsl Caustics.shader SeaFoam.shader Wake.shader"),
    ...modified("Assets/Shaders/Common", "Noise.hlsl Util.hlsl Fog.hlsl Depth.hlsl Lighting.hlsl"),
    ...modified("Packages/com.boatattack.water/Runtime/Scripts", "WaterSystem.cs GerstnerWavesJobs.cs"),
    ...modified("Packages", "manifest.json packages-lock.json"),
    tracked("README.md", null, "modified"),
    tracked("docs/physics.md", null, "added"),
  ];
  return entries.sort((a, b) => (a.path < b.path ? -1 : 1));
}

/** Made-up but stable line counts; shaders changed only line endings, models and textures are binary. */
export function mockChangeStats(entries: readonly Entry[]): ChangeStats {
  const stat = (path: string, salt: number): FileStat => {
    let h = salt;
    for (const c of path) {
      h = (h * 31 + c.charCodeAt(0)) >>> 0;
    }
    const binary = /\.(fbx|png|wav)$/.test(path);
    const eolOnly = path.startsWith("Assets/Shaders/");
    const lines = (h % 120) + 1;
    return { path, added: binary ? 0 : eolOnly ? lines : (h % 90) + 1, removed: binary ? 0 : eolOnly ? lines : (h >>> 8) % 40, binary, eolOnly };
  };
  const isNew = (e: Entry, side: "index" | "worktree") => e.kind === "untracked" || e[side] === "added";
  const side = (e: Entry, which: "index" | "worktree", salt: number) => (isNew(e, which) ? { ...stat(e.path, salt), removed: 0 } : stat(e.path, salt));
  return {
    staged: entries.filter((e) => e.index).map((e) => side(e, "index", 7)),
    unstaged: entries.filter((e) => e.worktree || e.kind === "untracked").map((e) => side(e, "worktree", 3)),
  };
}
