import { describe, expect, it } from "vitest";
import { capFit, capFitRows } from "./capFit";

// The setup's textLine: a 17 px line, baseline 13, capitals 9 rows; the screen scale is 1.
function box(tag = "span", style = ""): HTMLElement {
  const el = document.createElement(tag);
  el.style.cssText = `box-sizing: border-box; ${style}`;
  document.body.append(el);
  return el;
}

describe("capFit", () => {
  it("draws a box a pixel short and gives the pixel back below when its parity differs from the capitals'", () => {
    const el = box("button");
    const cleanup = capFit(24)(el) as () => void;
    expect(el.style.height).toBe("23px");
    expect(el.style.marginBottom).toBe("1px");
    expect(parseFloat(el.style.paddingTop) + parseFloat(el.style.height)).toBeGreaterThan(0);
    cleanup();
    expect(el.style.height).toBe("");
    expect(el.style.marginBottom).toBe("");
  });

  it("sizes a content-box box so its border box is the fit's", () => {
    const el = box("span", "box-sizing: content-box; border: 1px solid; display: flex; align-items: center");
    capFit(24)(el);
    const outer = parseFloat(el.style.height) + parseFloat(el.style.paddingTop) + parseFloat(el.style.paddingBottom) + 2;
    expect(outer).toBe(23);
  });

  it("gives no margin back inside a segmented frame", () => {
    const seg = box("span");
    seg.className = "seg";
    const el = document.createElement("button");
    seg.append(el);
    capFit(24)(el);
    expect(el.style.height).toBe("23px");
    expect(el.style.marginBottom).toBe("0px");
  });

  it("adds a pixel of top margin when centring in a row would land half a pixel off", () => {
    const odd = box("span", "--row-h: 24px");
    capFit(20, { within: { css: "--row-h", or: 99 } })(odd);
    expect(odd.style.height).toBe("19px");
    expect(odd.style.marginTop).toBe("0px");
    const even = box("span", "--row-h: 23px");
    capFit(20, { within: { css: "--row-h", or: 99 } })(even);
    expect(even.style.marginTop).toBe("1px");
  });

  it("takes the row height CSS falls back to when the variable isn't set, and fails loud on one that isn't px", () => {
    const el = box();
    capFit(20, { within: { css: "--nope", or: 23 } })(el);
    expect(el.style.marginTop).toBe("1px");
    expect(() => capFit(20, { within: { css: "--row-h", or: 24 } })(box("span", "--row-h: 2em"))).toThrow(/--row-h/);
  });
});

describe("capFitRows", () => {
  it("hands its rows the fit, keeping their height", () => {
    const list = box("ul", "--row-h-sm: 22px");
    const cleanup = capFitRows({ css: "--row-h-sm", or: 99 })(list) as () => void;
    expect(list.style.getPropertyValue("--fit-h")).toBe("22px");
    expect(list.style.getPropertyValue("--fit-mb")).toBe("0px");
    cleanup();
    expect(list.style.getPropertyValue("--fit-h")).toBe("");
  });
});
