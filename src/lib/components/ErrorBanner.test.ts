import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import ErrorBanner from "./ErrorBanner.svelte";

const LOCKED_REF = "error: cannot lock ref 'refs/remotes/origin/feature/x': exists";
const error = new Failure(LOCKED_REF, "refLocked");

describe("ErrorBanner", () => {
  it("offers the fix the explanation names", async () => {
    const onfix = vi.fn();
    render(ErrorBanner, { error, onfix });
    await fireEvent.click(screen.getByRole("button", { name: "Fetch & prune" }));
    expect(onfix).toHaveBeenCalledWith("fetchPrune");
  });

  it("runs a failed network action again only where the host can", async () => {
    const run = vi.fn();
    const offline = new Failure("fatal: unable to access 'https://github.com/x/y.git/'", "unreachable", { host: "github.com" });
    const view = render(ErrorBanner, { error: offline, onfix: vi.fn() });
    expect(screen.getByRole("alert")).toHaveTextContent("Can't reach github.com Check your connection or VPN.");
    expect(screen.queryByRole("button", { name: /Retry/ })).not.toBeInTheDocument();
    await view.rerender({ error: offline, retry: { label: "Retry push", run } });
    await fireEvent.click(screen.getByRole("button", { name: "Retry push" }));
    expect(run).toHaveBeenCalledOnce();
  });

  it("shows git's words on Details, or the job's log where there is one", async () => {
    const onlog = vi.fn();
    const view = render(ErrorBanner, { error });
    expect(screen.queryByText(LOCKED_REF)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(LOCKED_REF)).toBeInTheDocument();

    await view.rerender({ error, onlog });
    expect(screen.queryByText(LOCKED_REF)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Show log" }));
    expect(onlog).toHaveBeenCalledOnce();
  });

  it("says what the host knows better than the error, with its own ways out", async () => {
    const run = vi.fn();
    const instead = { title: "Can't switch to x yet", text: "your edits to a.cs would be overwritten", actions: [{ label: "Stash and switch", run, primary: true }] };
    render(ErrorBanner, { error, onfix: vi.fn(), instead });
    expect(screen.getByRole("alert")).toHaveTextContent("Can't switch to x yet your edits to a.cs would be overwritten");
    expect(screen.queryByRole("button", { name: "Fetch & prune" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Stash and switch" }));
    expect(run).toHaveBeenCalledOnce();
  });

  it("leaves out a fix the host can't do", () => {
    render(ErrorBanner, { error, onfix: vi.fn(), fixes: ["settings"] });
    expect(screen.queryByRole("button", { name: "Fetch & prune" })).not.toBeInTheDocument();
  });
});
