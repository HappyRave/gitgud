import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { UnityYamlDiff } from "$lib/api";
import UnityDiffView from "./UnityDiffView.svelte";

const SAMPLE: UnityYamlDiff = {
  path: "Assets/Prefabs/Ship.prefab",
  addedObjects: 1,
  removedObjects: 0,
  modifiedProperties: 2,
  objects: [
    {
      fileId: "10",
      objectPath: "Ship / Hull",
      component: "Transform",
      kind: "modified",
      properties: [
        {
          property: "m_LocalPosition",
          before: "{x: 0, y: 0, z: 0}",
          after: "{x: 2, y: 0, z: 0}",
          beforeDisplay: "{x: 0, y: 0, z: 0}",
          afterDisplay: "{x: 2, y: 0, z: 0}",
        },
      ],
    },
    {
      fileId: "20",
      objectPath: "Ship / Engine",
      component: "Thruster.cs",
      kind: "added",
      properties: [
        {
          property: "thrust",
          before: null,
          after: "45",
          beforeDisplay: null,
          afterDisplay: "45",
        },
      ],
    },
  ],
};

describe("UnityDiffView", () => {
  it("shows a card's first 200 properties, then twice as many per click, for that card only", async () => {
    const properties = Array.from({ length: 450 }, (_, i) => ({ ...SAMPLE.objects[0].properties[0], property: `points[${i}]` }));
    const objects = SAMPLE.objects.map((o) => ({ ...o, properties }));
    render(UnityDiffView, { diff: { ...SAMPLE, objects } });

    expect(screen.getAllByText("points[199]")).toHaveLength(2);
    expect(screen.queryByText("points[200]")).toBeNull();
    expect(screen.getAllByText(/250 more properties/)).toHaveLength(2);
    await fireEvent.click(screen.getAllByRole("button", { name: "Show more" })[0]);
    expect(screen.getAllByText("points[399]")).toHaveLength(1);
    expect(screen.getByText(/^50 more properties/)).toBeInTheDocument();
  });

  it("cuts a huge value and its tooltip", () => {
    const huge = "f".repeat(9_000);
    const objects = [{ ...SAMPLE.objects[0], properties: [{ property: "_typelessdata", before: null, after: huge, beforeDisplay: null, afterDisplay: huge }] }];
    render(UnityDiffView, { diff: { ...SAMPLE, objects } });
    const cell = screen.getByText(/7,000 characters hidden/).closest("td")!;
    expect(cell.title).toHaveLength(2000);
  });

  it("shows object hierarchy, component script names, and filters properties", async () => {
    render(UnityDiffView, { diff: SAMPLE });

    expect(screen.getByText("Ship / Hull")).toBeInTheDocument();
    expect(screen.getByText(/Thruster\.cs/)).toBeInTheDocument();
    expect(screen.getByText("{x: 2, y: 0, z: 0}")).toBeInTheDocument();

    await fireEvent.input(screen.getByLabelText("Filter objects or properties"), { target: { value: "thrust" } });
    // Applied once typing settles.
    expect(screen.getByText("Ship / Hull")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.queryByText("Ship / Hull")).toBeNull());
    expect(screen.getByText("Ship / Engine")).toBeInTheDocument();
  });
});
