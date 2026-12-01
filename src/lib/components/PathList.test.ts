import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import PathList from "./PathList.svelte";

describe("PathList", () => {
  it("splits each path into folder and file name, full path on hover", () => {
    render(PathList, { paths: ["Assets/Game/Manager/Catalog.cs", "README.md"] });
    const item = screen.getByTitle("Assets/Game/Manager/Catalog.cs");
    expect(item.querySelector(".dir")?.textContent).toBe("Assets/Game/Manager/");
    expect(item.querySelector(".name")?.textContent).toBe("Catalog.cs");
    expect(screen.getByTitle("README.md").querySelector(".dir")?.textContent).toBe("");
  });

  it("caps the list and counts the rest", () => {
    render(PathList, { paths: ["a", "b", "c"], max: 2 });
    expect(screen.getByText("and 1 more")).toBeTruthy();
    expect(screen.queryByTitle("c")).toBeNull();
  });
});
