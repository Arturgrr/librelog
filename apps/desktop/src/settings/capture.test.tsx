import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  platform: "linux",
  screenRecording: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => mocks.platform }));
vi.mock("~/shared/app-store", () => ({ isAppStoreBuild: () => false }));
vi.mock("@tauri-apps/api/path", () => ({
  appDataDir: async () => "/data",
  downloadDir: async () => "/home/me/Downloads",
  homeDir: async () => "/home/me",
}));
vi.mock("@anlg/plugin-annotate", () => ({
  commands: { screenRecording: mocks.screenRecording },
}));
vi.mock("@anlg/plugin-capture", () => ({
  commands: {
    systemShortcuts: async () => ({
      status: "ok",
      data: { area: true, fullscreen: true, options: true, replaced: false },
    }),
  },
}));
vi.mock("./capture-recent", () => ({ RecentCaptures: () => null }));
vi.mock("./capture-shortcuts", async (original) => ({
  ...(await original<typeof import("./capture-shortcuts")>()),
  CaptureShortcutRows: () => null,
}));
vi.mock("~/settings/queries", () => ({
  setSettingValue: vi.fn(),
  setSettingValues: vi.fn(),
  getStoredSettingValues: vi.fn(),
  useSetSettingValue: () => vi.fn(),
}));
const config = vi.hoisted(
  () =>
    ({
      capture_enabled: true,
      capture_save_to_folder: false,
      capture_replace_system_shortcuts: false,
      capture_image_format: "png",
      capture_record_fps: 30,
      capture_gif_fps: 15,
      capture_gif_max_width: 720,
      dictation_shortcuts: [],
      dictation_shortcut_modes: [],
    }) as Record<string, unknown>,
);
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => config[key] ?? false,
  useConfigValues: (keys: string[]) =>
    Object.fromEntries(keys.map((key) => [key, config[key] ?? false])),
  resolveConfigValues: vi.fn(),
}));

import { SettingsCapture } from "./capture";

import { useTabs } from "~/store/zustand/tabs";

afterEach(cleanup);

function renderPage() {
  useTabs.setState({ tabs: [], currentTab: null });
  useTabs.getState().openNew({ type: "settings", state: { tab: "capture" } });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SettingsCapture />
    </QueryClientProvider>,
  );
}

const openTab = (name: string) =>
  fireEvent.click(screen.getByRole("tab", { name }));
const shown = (title: string | RegExp) => screen.queryByText(title) !== null;

const MAC_ONLY = ["Countdown", "Record the microphone", "Record system audio"];

it("hides what only macOS has on Linux and says how the desktop asks and how to stop", () => {
  mocks.platform = "linux";
  renderPage();
  expect(shown("Replace the macOS screenshot shortcuts")).toBe(false);
  expect(shown("Screen Recording")).toBe(false);
  expect(shown(/asks before Librelog takes a screenshot/)).toBe(true);
  expect(shown(/this Mac/)).toBe(false);

  openTab("Images");
  expect(shown("Include the pointer")).toBe(false);

  openTab("Recordings");
  for (const title of MAC_ONLY) expect(shown(title)).toBe(false);
  expect(shown(/To stop a recording/)).toBe(true);
  expect(shown("Ask which screen to record again")).toBe(true);
  expect(mocks.screenRecording).not.toHaveBeenCalled();
});

it("keeps them on macOS", async () => {
  mocks.platform = "macos";
  mocks.screenRecording.mockResolvedValue({ status: "ok", data: "granted" });
  renderPage();
  expect(
    await screen.findByText("Replace the macOS screenshot shortcuts"),
  ).toBeTruthy();
  expect(shown("Screen Recording")).toBe(true);

  openTab("Images");
  expect(shown("Include the pointer")).toBe(true);

  openTab("Recordings");
  for (const title of MAC_ONLY) expect(shown(title)).toBe(true);
  expect(shown("Ask which screen to record again")).toBe(false);
});
