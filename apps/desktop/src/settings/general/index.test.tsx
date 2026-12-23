import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  useStoredSettingValuesQuery: vi.fn(),
  setSettingValues: vi.fn(),
  meetingSettingsProps: vi.fn(),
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
  useSetSettingValues: () => mocks.setSettingValues,
  useStoredSettingValuesQuery: mocks.useStoredSettingValuesQuery,
}));

vi.mock("./about", () => ({ AboutSettingsView: () => null }));
vi.mock("./app-settings", () => ({ AppSettingsView: () => null }));
vi.mock("./audio-settings", () => ({
  AudioSettingsView: () => <span>Audio settings</span>,
}));
vi.mock("./known-voices", () => ({ KnownVoices: () => null }));
vi.mock("./main-language", () => ({
  MainLanguageView: ({ value }: { value: string }) => (
    <span data-testid="main-language">{value}</span>
  ),
}));
vi.mock("./meeting-settings", () => ({
  MeetingSettingsView: (props: unknown) => {
    mocks.meetingSettingsProps(props);
    return <span>Meeting settings</span>;
  },
}));
vi.mock("./meeting-auto-stop", () => ({ MeetingAutoStopSettings: () => null }));
vi.mock("./browser-extension", () => ({
  BrowserExtensionSettings: () => null,
}));
vi.mock("./meeting-audio", () => ({ MeetingAudioSettings: () => null }));
vi.mock("./meeting-word-radar", () => ({
  MeetingWordRadarSetting: () => null,
}));
vi.mock("./meeting-app-log", () => ({ MeetingAppLogSetting: () => null }));
vi.mock("./contact-suggestions", () => ({
  ContactSuggestionsSetting: () => null,
}));
vi.mock("./meeting-shortcut", () => ({ MeetingShortcutSetting: () => null }));
vi.mock("./microphone-priority", () => ({
  MicrophonePrioritySetting: () => null,
}));
vi.mock("./network-proxy", () => ({ NetworkProxySetting: () => null }));
vi.mock("./notification", () => ({ NotificationSettingsView: () => null }));
vi.mock("./permissions", () => ({ Permissions: () => null }));
vi.mock("./sound-check", () => ({ SoundCheckSetting: () => null }));
vi.mock("./command-palette-shortcut", () => ({
  CommandPaletteShortcutSetting: () => null,
}));
vi.mock("./spoken-languages", () => ({ SpokenLanguagesView: () => null }));
vi.mock("./storage", () => ({ StorageSettingsView: () => null }));
vi.mock("./timezone", () => ({ TimezoneSelector: () => null }));
vi.mock("./week-start", () => ({ WeekStartSelector: () => null }));
vi.mock("./watched-folder", () => ({ WatchedFolderSettings: () => null }));

import { SettingsApp, SettingsMeetings } from "./index";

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

  it("persists meeting switch toggles", async () => {
    mocks.useStoredSettingValuesQuery.mockReturnValue({
      data: {
        values: {},
        hasValues: new Set(),
      },
      isLoading: false,
      error: null,
    });

    render(<SettingsMeetings />);

    const props = mocks.meetingSettingsProps.mock.lastCall?.[0] as {
      autoStopMeetings: {
        value: boolean;
        onChange: (value: boolean) => void;
      };
    };
    expect(props.autoStopMeetings.value).toBe(true);

    act(() => props.autoStopMeetings.onChange(false));

    await waitFor(() => {
      expect(mocks.setSettingValues).toHaveBeenCalledWith(
        expect.objectContaining({ auto_stop_meetings: false }),
      );
    });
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
