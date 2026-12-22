import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import LoadingBar from "./LoadingBar.svelte";

describe("LoadingBar", () => {
  it("names the bar after its label and shows the full label on hover", () => {
    render(LoadingBar, { label: "Waiting for SM_CemeteryTerrain.fbx and 120 more…", value: 0.5 });
    const bar = screen.getByRole("progressbar", { name: "Waiting for SM_CemeteryTerrain.fbx and 120 more…" });
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    expect(screen.getByTitle("Waiting for SM_CemeteryTerrain.fbx and 120 more…")).toBeInTheDocument();
    expect(bar).not.toHaveClass("wide");
  });

  it("sweeps without a value, and at 0 rather than showing an empty bar", () => {
    for (const value of [null, 0, 0.001]) {
      const { container, unmount } = render(LoadingBar, { label: "Cloning", value });
      expect(screen.getByRole("progressbar")).not.toHaveAttribute("aria-valuenow");
      expect(container.querySelector(".bar")).toHaveClass("job-sweep");
      unmount();
    }
  });

  it("keeps a fixed width when asked, for labels that change while it shows", () => {
    render(LoadingBar, { label: "Loading textures 3 / 132", wide: true });
    expect(screen.getByRole("progressbar")).toHaveClass("wide");
  });
});
