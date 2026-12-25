import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  platform: "windows",
  config: {} as Record<string, unknown>,
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => mocks.platform }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isMaximized: () => Promise.resolve(false),
    onResized: () => Promise.resolve(() => {}),
  }),
}));
vi.mock("@anlg/plugin-sfx", () => ({
  commands: {
    play: () => Promise.resolve(),
    stop: () => Promise.resolve(),
    setVolume: () => Promise.resolve(),
  },
}));
vi.mock("~/capture/system", () => ({
  captureAvailable: () => false,
  captureOnLinux: () => false,
}));
vi.mock("~/annotate/system", () => ({ annotateAvailable: () => false }));
vi.mock("./capture", () => ({
  CaptureStep: () => null,
  useSkipCapture: (onNext: () => void) => onNext,
}));
vi.mock("./final", () => ({
  FinalStep: ({ onDone }: { onDone?: () => void }) => (
    <button onClick={onDone}>Final step</button>
  ),
}));
vi.mock("./language-picker", () => ({ WelcomeLanguagePicker: () => null }));
vi.mock("./permissions", () => ({
  PermissionsSection: () => null,
  DictationPermissions: () => null,
}));
vi.mock("~/dictation/lifecycle", () => ({
  DictationLifecycle: () => null,
  waitForDictationCleanup: () => Promise.resolve(),
}));
vi.mock("~/shortcuts/desktop", () => ({
  DesktopShortcutsNote: () => null,
}));
vi.mock("~/shared/window-shell", () => ({
  StandaloneWindowShell: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("~/contexts/notifications", () => ({
  NotificationProvider: ({ children }: { children: ReactNode }) => children,
  useNotifications: () => ({ activeDownloads: [] }),
}));
vi.mock("~/settings/queries", () => ({
  useSettingsReady: () => true,
  setSettingValue: vi.fn(),
  setSettingValues: vi.fn(),
}));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => mocks.config[key],
  useConfigValues: (keys: readonly string[]) =>
    Object.fromEntries(keys.map((key) => [key, mocks.config[key]])),
}));
vi.mock("~/settings/ai/stt", () => ({ SttModelPicker: () => null }));
vi.mock("~/settings/ai/llm", () => ({ LlmModelPicker: () => null }));
vi.mock("~/settings/hydration-boundary", () => ({
  SettingsHydrationBoundary: ({ children }: { children: ReactNode }) =>
    children,
}));
vi.mock("~/settings/providers", () => ({
  useAiProviders: (type: string) =>
    type === "llm"
      ? {
          "llm:openai": {
            type: "llm",
            base_url: "https://api.openai.com/v1",
            api_key: "sk-key",
          },
        }
      : {},
}));
vi.mock("~/settings/ai/shared", async (importOriginal) => ({
  ...(await importOriginal<typeof import("~/settings/ai/shared")>()),
  useProviderAvailability: (type: string) =>
    type === "llm" ? { openai: true } : {},
}));
vi.mock("~/settings/ai/stt/health", () => ({
  useConnectionHealth: () => ({ status: null }),
}));
vi.mock("~/settings/ai/llm/health", () => ({
  useConnectionHealth: () => ({ status: "success" }),
}));

import { saveOnboardingStep } from "./config";
import { StandaloneOnboardingScreen, TabContentOnboarding } from "./index";

import { useTabs } from "~/store/zustand/tabs";

beforeEach(() => {
  mocks.platform = "windows";
  localStorage.clear();
  Element.prototype.scrollIntoView = vi.fn();
  mocks.config = {
    current_llm_provider: "openai",
    current_llm_model: "gpt-5.5",
    dictation_enabled: false,
    dictation_shortcuts: ["Control+Alt+Space"],
    dictation_hands_free: true,
    dictation_shortcut_modes: [],
  };
});

afterEach(cleanup);

function renderOnboarding() {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <StandaloneOnboardingScreen onFinish={vi.fn()} />
    </QueryClientProvider>,
  );
}

test("going on without a transcription model and skipping meetings and dictation reaches the last step, and a restart stays there", async () => {
  renderOnboarding();

  fireEvent.click(
    screen.getByRole("button", { name: "Continue without a model" }),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Continue to Intelligence" }),
    ).toBeNull(),
  );
  const toMeetings = screen.getByRole("button", { name: "Continue" });
  expect((toMeetings as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(toMeetings);

  expect(await screen.findByText("Your meetings")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));

  expect(await screen.findByText("Try dictation")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));
  expect(await screen.findByText("Final step")).toBeTruthy();

  cleanup();
  renderOnboarding();
  expect(screen.getByText("Final step")).toBeTruthy();
});

test("Linux setup shows the landscape without playing a video", () => {
  mocks.platform = "linux";
  const { container } = renderOnboarding();

  expect(
    container.querySelector('img[src="/assets/onboarding-poster.jpg"]'),
  ).toBeTruthy();
  expect(container.querySelector("video")).toBeNull();
  for (const name of ["Minimize", "Maximize", "Close"]) {
    expect(screen.getByRole("button", { name })).toBeTruthy();
  }
});

test("the first setup has the undecorated window's buttons", () => {
  renderOnboarding();

  for (const name of ["Minimize", "Maximize", "Close"]) {
    expect(screen.getByRole("button", { name })).toBeTruthy();
  }
});

test("a setup gone through again starts over, and leaving or ending it goes back to the app", async () => {
  const start = () => {
    saveOnboardingStep(null);
    useTabs.getState().openNew({ type: "settings" });
    useTabs.getState().openNew({ type: "onboarding" });
    const tab = useTabs.getState().currentTab;
    if (tab?.type !== "onboarding") throw new Error("not opened");
    render(
      <QueryClientProvider client={new QueryClient()}>
        <TabContentOnboarding tab={tab} />
      </QueryClientProvider>,
    );
  };
  const types = () => useTabs.getState().tabs.map(({ type }) => type);

  saveOnboardingStep("final");
  start();
  expect(screen.queryByText("Final step")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Leave the setup" }));
  expect(useTabs.getState().currentTab?.type).toBe("settings");
  expect(types()).not.toContain("onboarding");

  cleanup();
  start();
  fireEvent.click(
    screen.getByRole("button", { name: "Continue without a model" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
  fireEvent.click(await screen.findByRole("button", { name: "Skip" }));
  await screen.findByText("Try dictation");
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));
  fireEvent.click(await screen.findByText("Final step"));
  expect(useTabs.getState().currentTab?.type).toBe("empty");
  expect(types()).not.toContain("onboarding");
});
