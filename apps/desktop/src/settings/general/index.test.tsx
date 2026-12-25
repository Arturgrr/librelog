import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  useStoredSettingValuesQuery: vi.fn(),
  setSettingValues: vi.fn(),
}));

vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({
    data: { configured: true },
    isLoading: false,
  }),
  useMutation: () => ({
    isPending: false,
    variables: undefined,
    mutate: vi.fn(),
  }),
  useQueryClient: () => ({ invalidateQueries: vi.fn() }),
}));

vi.mock("~/settings/queries", () => ({
  setSettingValue: vi.fn(),
  useSetSettingValue: () => vi.fn(),
  useSetSettingValues: () => mocks.setSettingValues,
  useStoredSettingValuesQuery: mocks.useStoredSettingValuesQuery,
}));

vi.mock("~/shared/config", async (original) => ({
  ...(await original<typeof import("~/shared/config")>()),
  useConfigValue: () => "tasks",
}));
vi.mock("./about", () => ({ AboutSettingsView: () => null }));
vi.mock("./app-settings", () => ({
  AppSettingsView: () => null,
  AutomaticUpdatesSetting: () => null,
}));
vi.mock("./main-language", () => ({
  MainLanguageView: ({ value }: { value: string }) => (
    <span data-testid="main-language">{value}</span>
  ),
}));
vi.mock("./network-proxy", () => ({ NetworkProxySetting: () => null }));
vi.mock("./set-up-again", () => ({ SetUpAgainSetting: () => null }));
vi.mock("./spoken-languages", () => ({ SpokenLanguagesView: () => null }));
vi.mock("~/setup/card", () => ({ SetupList: () => null }));
vi.mock("./storage", () => ({ StorageSettingsRows: () => null }));
vi.mock("./timezone", () => ({ TimezoneSelector: () => null }));
vi.mock("./week-start", () => ({ WeekStartSelector: () => null }));
vi.mock("~/settings/release-notes", () => ({ ReleaseNotes: () => null }));

import { SettingsApp } from "./index";

describe("SettingsApp", () => {
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it("waits for SQLite settings before constructing the form", () => {
    mocks.useStoredSettingValuesQuery.mockReturnValue({
      data: undefined,
      isLoading: true,
      error: null,
    });

    render(<SettingsApp />);

    expect(screen.getByLabelText("Loading settings")).toBeTruthy();
  });

  it("constructs the form from the hydrated SQLite values", () => {
    mocks.useStoredSettingValuesQuery.mockReturnValue({
      data: {
        values: {
          ai_language: "ko",
          spoken_languages: JSON.stringify(["en"]),
        },
        hasValues: new Set(["ai_language", "spoken_languages"]),
      },
      isLoading: false,
      error: null,
    });

    render(<SettingsApp />);

    expect(screen.getByTestId("main-language").textContent).toBe("ko");
  });

  it("persists the main-language summary option without removing Korean transcription", async () => {
    mocks.useStoredSettingValuesQuery.mockReturnValue({
      data: {
        values: { ai_language: "en", spoken_languages: '["ko"]' },
        hasValues: new Set(["ai_language", "spoken_languages"]),
      },
      isLoading: false,
      error: null,
    });

    render(<SettingsApp />);
    fireEvent.click(
      screen.getByRole("switch", { name: "Use main language for summaries" }),
    );

    await waitFor(() => {
      expect(mocks.setSettingValues).toHaveBeenCalledWith(
        expect.objectContaining({
          summary_use_main_language: true,
          ai_language: "en",
          spoken_languages: '["ko"]',
        }),
      );
    });
  });
});
