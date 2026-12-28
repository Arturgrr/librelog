import { beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  loadWebviewState: vi.fn(),
  saveWebviewState: vi.fn(),
}));

vi.mock("~/types/tauri.gen", () => ({ commands: mocks }));

const WIDTH = "librelog:list-width";

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  localStorage.clear();
  mocks.saveWebviewState.mockResolvedValue({ status: "ok", data: null });
});

it("fills an empty localStorage from the file, without what isn't listed", async () => {
  mocks.loadWebviewState.mockResolvedValue({
    status: "ok",
    data: { [WIDTH]: "300", other: "1" },
  });
  const { initializeWebviewState } = await import("./webview-state");
  expect(await initializeWebviewState()).toBe(true);
  expect({ ...localStorage }).toEqual({ [WIDTH]: "300" });
});

it("keeps what localStorage has, and copies it and later changes to the file", async () => {
  localStorage.setItem(WIDTH, "310");
  mocks.loadWebviewState.mockResolvedValue({
    status: "ok",
    data: { [WIDTH]: "300" },
  });
  const { initializeWebviewState, setWebviewState, flushWebviewState } =
    await import("./webview-state");
  expect(await initializeWebviewState()).toBe(false);
  await flushWebviewState();
  expect(mocks.saveWebviewState).toHaveBeenLastCalledWith({ [WIDTH]: "310" });
  setWebviewState(WIDTH, "320");
  await flushWebviewState();
  expect(mocks.saveWebviewState).toHaveBeenLastCalledWith({ [WIDTH]: "320" });
});

it("never writes over a file it could not read", async () => {
  localStorage.setItem(WIDTH, "310");
  vi.spyOn(console, "error").mockImplementation(() => {});
  mocks.loadWebviewState.mockResolvedValue({ status: "error", error: "newer" });
  const { initializeWebviewState, setWebviewState, flushWebviewState } =
    await import("./webview-state");
  expect(await initializeWebviewState()).toBe(false);
  setWebviewState(WIDTH, "320");
  await flushWebviewState();
  expect(mocks.saveWebviewState).not.toHaveBeenCalled();
});
