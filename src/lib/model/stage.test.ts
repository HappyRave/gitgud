import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const pmremDispose = vi.hoisted(() => vi.fn());

vi.mock("three", async (original) => {
  const three = await original<typeof import("three")>();
  class FakeRenderer {
    domElement: HTMLCanvasElement;
    shadowMap = { enabled: false, type: 0, autoUpdate: true, needsUpdate: false };
    toneMapping = 0;
    autoClear = true;
    constructor({ canvas }: { canvas: HTMLCanvasElement }) {
      this.domElement = canvas;
    }
    setPixelRatio() {}
    setClearColor() {}
    setSize() {}
    setViewport() {}
    setScissor() {}
    setScissorTest() {}
    render() {}
    compileAsync() {
      return Promise.resolve();
    }
    dispose() {}
    forceContextLoss() {}
  }
  class FakePmrem {
    fromScene() {
      return { texture: new three.Texture(), dispose: pmremDispose };
    }
    dispose() {}
  }
  return { ...three, WebGLRenderer: FakeRenderer, PMREMGenerator: FakePmrem };
});

vi.mock("./materials", async (original) => ({
  ...(await original<typeof import("./materials")>()),
  ShadingKit: class {
    dispose() {}
  },
}));

const { ModelStage } = await import("./stage");

describe("ModelStage frame loop", () => {
  let frames: FrameRequestCallback[] = [];
  let clock = 0;
  const runFrames = (n: number) => {
    for (let i = 0; i < n && frames.length; i++) {
      clock += 16;
      frames.shift()!(clock);
    }
  };

  beforeEach(() => {
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    vi.stubGlobal("cancelAnimationFrame", () => (frames = []));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("sleeps once nothing moves, and wakes on orbit input or a change", () => {
    const canvas = document.createElement("canvas");
    const stage = new ModelStage(canvas);
    expect(frames).toHaveLength(1);

    runFrames(5);
    expect(frames).toHaveLength(0);

    canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: 100 }));
    expect(frames).toHaveLength(1);
    runFrames(200);
    expect(frames).toHaveLength(0);

    stage.playing = true;
    expect(frames).toHaveLength(1);
    stage.playing = false;
    runFrames(2);
    expect(frames).toHaveLength(0);

    stage.dispose();
    expect(pmremDispose).toHaveBeenCalledTimes(1);
    canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: 100 }));
    expect(frames).toHaveLength(0);
  });

  it("lights and draws the view again once a lost WebGL context is back", () => {
    pmremDispose.mockClear();
    const canvas = document.createElement("canvas");
    const stage = new ModelStage(canvas);
    runFrames(5);
    canvas.dispatchEvent(new Event("webglcontextlost"));
    expect(frames).toHaveLength(0);
    canvas.dispatchEvent(new Event("webglcontextrestored"));
    expect(pmremDispose, "the lost light").toHaveBeenCalledTimes(1);
    expect(frames).toHaveLength(1);
    stage.dispose();
    expect(pmremDispose).toHaveBeenCalledTimes(2);
  });
});
