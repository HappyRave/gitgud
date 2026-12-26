import { describe, expect, it, vi } from "vitest";
import { PickList } from "./pickList.svelte";

const press = (list: PickList<string>, key: string) => {
  const event = new KeyboardEvent("keydown", { key, cancelable: true });
  return { taken: list.onkeydown(event), stopped: event.defaultPrevented };
};

describe("PickList", () => {
  it("goes round with the arrows and picks with Enter", () => {
    const onpick = vi.fn();
    const list = new PickList(() => ["a", "b", "c"], onpick);
    press(list, "ArrowUp");
    expect(list.at).toBe(2);
    press(list, "ArrowDown");
    expect(list.at).toBe(0);
    press(list, "ArrowDown");
    expect(press(list, "Enter")).toEqual({ taken: true, stopped: true });
    expect(onpick).toHaveBeenCalledExactlyOnceWith("b");
  });

  it("steps over rows that can't be picked, and never lands on one", () => {
    const list = new PickList(() => ["-a", "b", "-c", "d"], vi.fn(), (row) => !row.startsWith("-"));
    expect(list.at).toBe(1);
    press(list, "ArrowDown");
    expect(list.at).toBe(3);
    press(list, "ArrowDown");
    expect(list.at).toBe(1);
  });

  it("goes back to the first row that can be picked when asked for the top", () => {
    const list = new PickList(() => ["-a", "b", "c"], vi.fn(), (row) => !row.startsWith("-"));
    list.go(2);
    list.go(0);
    expect(list.at).toBe(1);
  });

  it("stays inside a list that got shorter", () => {
    let rows = $state(["a", "b", "c"]);
    const list = new PickList(() => rows, vi.fn());
    list.go(2);
    rows = ["a", "b"];
    expect(list.at).toBe(1);
    press(list, "ArrowUp");
    expect(list.at).toBe(0);
  });

  it("starts from either end with nothing highlighted, and leaves Enter to the form", () => {
    const onpick = vi.fn();
    const list = new PickList(() => ["a", "b", "c"], onpick);
    list.go(-1);
    expect(press(list, "Enter")).toEqual({ taken: false, stopped: false });
    press(list, "ArrowUp");
    expect(list.at).toBe(2);
    list.go(-1);
    press(list, "ArrowDown");
    expect(list.at).toBe(0);
    expect(onpick).not.toHaveBeenCalled();
  });

  it("highlights nothing in an empty list, or one with nothing to pick", () => {
    expect(new PickList(() => [], vi.fn()).at).toBe(-1);
    const none = new PickList(() => ["a"], vi.fn(), () => false);
    press(none, "ArrowDown");
    expect(none.at).toBe(-1);
  });

  it("scrolls to the highlighted option", () => {
    const list = new PickList(() => ["a", "b"], vi.fn());
    list.go(1);
    const ul = document.createElement("ul");
    ul.innerHTML = `<li role="presentation"></li><li><button role="option"></button></li><li><button role="option"></button></li>`;
    const [, second] = ul.querySelectorAll<HTMLElement>("[role='option']");
    second.scrollIntoView = vi.fn();
    list.follow(ul);
    expect(second.scrollIntoView).toHaveBeenCalledWith({ block: "nearest" });
  });
});
