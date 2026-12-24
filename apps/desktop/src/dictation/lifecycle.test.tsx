import { act, cleanup, render, waitFor } from "@testing-library/react";
import { MockLanguageModelV3 } from "ai/test";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  connection: null as {
    provider: string;
    model: string;
    apiKey: string;
    baseUrl: string;
  } | null,
  platform: "macos",
  vocabulary: [] as { term: string; soundsLike: string[] }[],
  settings: {
    dictation_enabled: true,
    dictation_shortcuts: ["Control+Alt+Space"],
    dictation_hands_free: false,
    dictation_shortcut_modes: [],
    dictation_cancel_shortcut: "Escape",
    dictation_raw_shortcut: "",
    microphone_device: "",
    microphone_priority: [],
    dictation_avoid_bluetooth_microphone: true,
  } as Record<string, unknown>,
  meeting: { status: "inactive", loading: false },
  configure: vi.fn(),
  setActive: vi.fn(),
  setProcessing: vi.fn(async () => ({ status: "ok", data: null })),
  hud: vi.fn(),
  checkInsertion: vi.fn(),
  frontmostApp: vi.fn(),
  startSystemRecording: vi.fn(),
  setWarmMicrophone: vi.fn(async () => ({ status: "ok", data: null })),
  stopRecording: vi.fn(),
  cancelRecording: vi.fn(),
  discardRecording: vi.fn(),
  insertText: vi.fn(),
  insertDictation: vi.fn(),
  typeDictationLive: vi.fn(),
  finishLiveTyping: vi.fn(),
  readDictationField: vi.fn(),
  prepareDictationRefinement: vi.fn(),
  resolveDictationRefinement: vi.fn(),
  dictationOutputWantsClipboard: vi.fn(),
  finishDictationOutput: vi.fn(),
  model: null as unknown,
  cleanupModel: null as unknown,
  rankDictationTerms: vi.fn(),
  recordUsedTerms: vi.fn(),
  checkPermission: vi.fn(),
  getCaptureState: vi.fn(),
  runBatch: vi.fn(),
  play: vi.fn(async () => true),
  setSettingValue: vi.fn(async (key: string, value: unknown) => {
    mocks.settings[key] = value;
  }),
  recordDictation: vi.fn(),
  holdLocalModel: vi.fn(),
  releaseModel: vi.fn(),
  keepOnClipboard: vi.fn(),
  copyDictation: vi.fn(),
  stopTranscription: vi.fn(),
  saveVoiceMemo: vi.fn(),
  sendAfterInsert: vi.fn(),
  cancelDictationSend: vi.fn(async () => {}),
  cancelRecordingKeepingAudio: vi.fn(),
  readDictationMode: vi.fn(async (): Promise<string | null> => null),
  readClipboard: vi.fn(async () => "Copied text"),
  unlisten: vi.fn(),
  listener: null as
    | ((event: { payload: { type: string; source?: number } }) => void)
    | null,
}));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    constructor(public onmessage: (event: unknown) => void) {}
  },
}));
vi.mock("~/stt/useSTTConnection", () => ({
  useSTTConnection: () => ({
    conn: mocks.connection,
  }),
}));
vi.mock("~/ai/hooks/useLLMConnection", () => ({
  useLanguageModel: () => mocks.model,
  useDictationCleanupModel: () => mocks.cleanupModel ?? mocks.model,
  useDictationCleanupPrewarm: () => () => {},
  useDictationCleanupRunsLocally: () => false,
}));
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => mocks.platform }));
vi.mock("~/settings/queries", () => ({
  useSettingsReady: () => true,
  setSettingValue: mocks.setSettingValue,
  useStoredSettingValues: () => ({ values: mocks.settings }),
}));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => mocks.settings[key],
  useConfigValues: (keys: string[]) =>
    Object.fromEntries(keys.map((key) => [key, mocks.settings[key]])),
  useDictionaryEntries: () => mocks.vocabulary,
}));
vi.mock("~/stt/contexts", () => ({
  useListener: (select: (state: unknown) => unknown) =>
    select({ live: mocks.meeting, stopTranscription: mocks.stopTranscription }),
}));
vi.mock("~/stt/useRunBatch", async (importOriginal) => ({
  ...(await importOriginal<typeof import("~/stt/useRunBatch")>()),
  useRunBatch: () => mocks.runBatch,
}));
vi.mock("~/stt/local-model-hold", () => ({
  holdLocalModelUntilReleased: mocks.holdLocalModel,
}));
vi.mock("@anlg/plugin-shortcut", () => ({
  commands: {
    configure: mocks.configure,
    setActive: mocks.setActive,
    setProcessing: mocks.setProcessing,
  },
  events: {
    shortcutEvent: {
      listen: vi.fn(async (listener) => {
        mocks.listener = listener;
        return mocks.unlisten;
      }),
    },
  },
}));
vi.mock("./history/store", () => ({
  recordDictation: mocks.recordDictation,
  dictationsSince: async () => [],
}));
vi.mock("./memo", () => ({ saveVoiceMemo: mocks.saveVoiceMemo }));
vi.mock("./mute", () => ({ DictationMute: () => null }));
vi.mock("./sound-settings", () => ({ SoundSettings: () => null }));
vi.mock("./clamshell-microphone", () => ({
  ClamshellMicrophone: () => null,
}));
vi.mock("./multimodal", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./multimodal")>()),
  useAudioDictationModel: () => null,
}));
vi.mock("./input-channels", () => ({ InputChannels: () => null }));
vi.mock("./send", () => ({
  sendAfterInsert: async (asked: boolean) =>
    asked ? { apps: [], key: "return" } : null,
}));
vi.mock("./clipboard", () => ({
  keepOnClipboard: mocks.keepOnClipboard,
  copyDictation: mocks.copyDictation,
}));
vi.mock("./learning", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./learning")>()),
  recordUsedTerms: mocks.recordUsedTerms,
}));
vi.mock("@anlg/plugin-dictation", async () => ({
  commands: {
    ...(await import("./controller-test-core")).TestDictationCore.commands(),
    hud: mocks.hud,
    checkInsertion: mocks.checkInsertion,
    frontmostApp: mocks.frontmostApp,
    startSystemRecording: mocks.startSystemRecording,
    setWarmMicrophone: mocks.setWarmMicrophone,
    stopRecording: mocks.stopRecording,
    cancelRecording: mocks.cancelRecording,
    discardRecording: mocks.discardRecording,
    skipLongPauses: async () => ({ status: "ok", data: null }),
    dropDictationGhostText: async (text: string) => text,
    stripDictationStopPhrase: async (text: string) =>
      text.replace(/,?\s*stop dictation\.?$/iu, ""),
    stripDictationSendPhrase: async (text: string) =>
      /,?\s*send it\.?$/iu.test(text)
        ? text.replace(/,?\s*send it\.?$/iu, "")
        : null,
    cancelDictationSend: mocks.cancelDictationSend,
    cancelRecordingKeepingAudio: mocks.cancelRecordingKeepingAudio,
    insertText: mocks.insertText,
    // What a fitted insertion typed, as heard; `insertText` decides how it went.
    insertDictation: async (
      text: string,
      mode: unknown,
      exclusions: unknown,
      send: unknown,
    ) => {
      mocks.insertDictation(text, mode, exclusions);
      mocks.sendAfterInsert(send);
      const result = await mocks.insertText(text);
      return result.status === "ok"
        ? { status: "ok", data: { text, noField: result.data === "noField" } }
        : result;
    },
    typeDictationLive: mocks.typeDictationLive,
    finishLiveTyping: mocks.finishLiveTyping,
    readDictationField: mocks.readDictationField,
    prepareDictationRefinement: mocks.prepareDictationRefinement,
    resolveDictationRefinement: mocks.resolveDictationRefinement,
    dictationOutputWantsClipboard: mocks.dictationOutputWantsClipboard,
    finishDictationOutput: mocks.finishDictationOutput,
    rankDictationTerms: mocks.rankDictationTerms,
    readDictationMode: mocks.readDictationMode,
  },
}));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  readText: mocks.readClipboard,
}));
vi.mock("@anlg/plugin-permissions", () => ({
  commands: { checkPermission: mocks.checkPermission },
}));
vi.mock("@anlg/plugin-transcription", () => ({
  commands: {
    getCaptureState: mocks.getCaptureState,
    setMicExcludedForDictation: async () => ({ status: "ok", data: null }),
    setVirtualMicrophoneDictating: async () => null,
  },
}));
vi.mock("@anlg/plugin-sfx", () => ({ commands: { playCue: mocks.play } }));
vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { error: vi.fn(), warning: vi.fn() },
}));

import { commands as dictation } from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  DictationLifecycle,
  useDictationStatus,
  waitForDictationCleanup,
} from "./lifecycle";

const USED = { provider: "deepgram", model: "nova-3", languages: ["en"] };

/** A batch transcription that hears `text`. */
const hears =
  (text: string) =>
  async (
    _path: string,
    options: { handlePersist: (words: object[]) => void },
  ) => {
    options.handlePersist([{ text, start_ms: 0 }]);
    return USED;
  };

/** The Rust recorder reports each capture's end over its channel. */
const endCapture = () => {
  const channel = mocks.startSystemRecording.mock.lastCall?.[3];
  channel?.onmessage({ type: "ended" });
};

describe("dictation access and lifecycle", () => {
  afterEach(async () => {
    cleanup();
    await waitForDictationCleanup();
  });
  it("retains the last transcript through reconfiguration and clears it when disabled", async () => {
    const { rerender } = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    useDictationStatus.setState({ lastTranscript: "Recover this text" });
    mocks.settings.dictation_shortcuts = ["Control+Alt+Space", "Fn"];
    rerender(<DictationLifecycle />);
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith(
        [
          { shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" },
          { shortcut: "Fn", mode: "holdOrDoubleTap" },
        ],
        ["Escape"],
      ),
    );
    expect(useDictationStatus.getState().lastTranscript).toBe(
      "Recover this text",
    );
    mocks.settings.dictation_enabled = false;
    rerender(<DictationLifecycle />);
    expect(useDictationStatus.getState().lastTranscript).toBe("");
  });

  it("unregisters dictation while capturing a shortcut and restores it afterwards", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    act(() => useDictationStatus.setState({ capturingShortcut: true }));
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith([], []),
    );
    expect(useDictationStatus.getState().ready).toBe(false);
    act(() => useDictationStatus.setState({ capturingShortcut: false }));
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith(
        [{ shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" }],
        ["Escape"],
      ),
    );
    expect(mocks.startSystemRecording).not.toHaveBeenCalled();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    useDictationStatus.setState({
      capturingShortcut: false,
      shortcutsPaused: false,
    });
    mocks.platform = "macos";
    mocks.vocabulary = [];
    mocks.connection = null;
    mocks.settings.dictation_live_preview = false;
    mocks.settings.dictation_live_typing_canvas = false;
    mocks.settings.dictation_sounds = true;
    mocks.settings.dictation_sound_set = "librelog";
    mocks.settings.dictation_sound_volume = 100;
    mocks.settings.dictation_enabled = true;
    mocks.settings.dictation_shortcuts = ["Control+Alt+Space"];
    mocks.settings.microphone_device = "";
    mocks.settings.dictation_audio_behavior = "nothing";
    mocks.settings.dictation_hud_position = "top";
    mocks.settings.dictation_hud_follow_pointer = false;
    mocks.settings.dictation_hud_bottom_gap = 24;
    mocks.settings.dictation_presets = "[]";
    mocks.settings.dictation_learning = false;
    mocks.settings.dictation_warm_microphone = false;
    mocks.meeting = { status: "inactive", loading: false };
    mocks.listener = null;
    for (const fn of [
      mocks.runBatch,
      mocks.stopRecording,
      mocks.cancelRecording,
    ])
      fn.mockReset();
    for (const fn of [
      mocks.configure,
      mocks.setActive,
      mocks.hud,
      mocks.checkInsertion,
      mocks.startSystemRecording,
      mocks.discardRecording,
      mocks.insertText,
    ])
      fn.mockResolvedValue({ status: "ok", data: null });
    mocks.frontmostApp.mockResolvedValue({
      status: "ok",
      data: { name: "Notes", id: "com.apple.Notes" },
    });
    mocks.recordDictation.mockResolvedValue({ audioKept: false });
    mocks.holdLocalModel.mockReturnValue(mocks.releaseModel);
    mocks.rankDictationTerms.mockResolvedValue([]);
    mocks.recordUsedTerms.mockResolvedValue(undefined);
    mocks.keepOnClipboard.mockResolvedValue(undefined);
    mocks.copyDictation.mockResolvedValue(undefined);
    mocks.settings.dictation_output_mode = "paste";
    mocks.model = null;
    mocks.cleanupModel = null;
    mocks.settings.dictation_voice_edit = false;
    mocks.readDictationField.mockResolvedValue({
      text: null,
      selection: null,
      fingerprint: null,
      context: null,
    });
    mocks.prepareDictationRefinement.mockImplementation(
      async (request: { text: string }) => ({
        type: "done",
        outcome: { type: "raw", text: request.text, reason: "cleanupOff" },
      }),
    );
    mocks.cancelRecording.mockImplementation(async () => {
      endCapture();
      return { status: "ok", data: null };
    });
    mocks.checkPermission.mockResolvedValue({
      status: "ok",
      data: "authorized",
    });
    mocks.getCaptureState.mockResolvedValue({ status: "ok", data: "inactive" });
    mocks.stopRecording.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: { filePath: "/tmp/dictation.wav", durationMs: 1_000 },
      };
    });
    mocks.stopTranscription.mockResolvedValue(undefined);
    mocks.runBatch.mockImplementation(hears("Hello"));
    useDictationStatus.setState({
      ready: false,
      phase: "idle",
      lastTranscript: "",
      error: null,
      retry: 0,
      cancel: null,
    });
  });

  it("does not register shortcuts when disabled", async () => {
    mocks.settings.dictation_enabled = false;
    render(<DictationLifecycle />);
    await act(async () => {});
    expect(mocks.configure).not.toHaveBeenCalled();
    expect(mocks.startSystemRecording).not.toHaveBeenCalled();
  });

  it("dictates into other apps while a meeting records, without playing cues into it", async () => {
    mocks.meeting.status = "active";
    mocks.getCaptureState.mockResolvedValue({ status: "ok", data: "active" });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.play).not.toHaveBeenCalled();
  });

  it("keeps a dictation going when a meeting starts during it", async () => {
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    mocks.meeting = { status: "active", loading: false };
    view.rerender(<DictationLifecycle />);
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.cancelRecording).not.toHaveBeenCalled();
  });

  it.each([
    ["a self-hosted server", "http://127.0.0.1:50060", false],
    ["a cloud provider", "https://api.deepgram.com", true],
  ])(
    "during a meeting, opens a live connection to %s only if it can take a second one",
    async (_target, baseUrl, streams) => {
      mocks.meeting.status = "active";
      mocks.connection = {
        provider: "deepgram",
        model: "nova-3",
        apiKey: "test",
        baseUrl,
      };
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed" } });
      });
      expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
        streams ? expect.objectContaining({ baseUrl }) : null,
      );
    },
  );

  it("registers Dictate without processing after the dictation shortcuts and saves what it starts as raw", async () => {
    mocks.settings.dictation_raw_shortcut = "Control+Alt+KeyR";
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      expect(mocks.configure).toHaveBeenCalledWith(
        [
          { shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" },
          { shortcut: "Control+Alt+KeyR", mode: "holdOrDoubleTap" },
        ],
        ["Escape"],
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed", source: 1 } });
      });
      await act(async () => {
        mocks.listener?.({ payload: { type: "released" } });
      });
      await waitFor(() =>
        expect(mocks.recordDictation).toHaveBeenCalledWith(
          expect.objectContaining({ raw: true, finalText: "Hello" }),
        ),
      );
    } finally {
      mocks.settings.dictation_raw_shortcut = "";
    }
  });

  it("registers without an account or plan and inserts into the captured field", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    expect(mocks.configure).toHaveBeenCalledWith(
      [{ shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" }],
      ["Escape"],
    );
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.startSystemRecording).toHaveBeenCalledWith(
      null,
      expect.stringMatching(/^system-dictation-/u),
      null,
      expect.anything(),
      expect.anything(),
      {
        pressedAtMs: expect.any(Number),
        startCue: expect.anything(),
      },
      true,
      null,
      null,
    );
    // The open microphone leaves the start cue, which follows the press,
    // out of the pre-roll.
    const [, , , , , { pressedAtMs, startCue: cue }] =
      mocks.startSystemRecording.mock.lastCall!;
    expect(cue.startMs).toBeGreaterThanOrEqual(pressedAtMs);
    expect(cue.endMs).toBeGreaterThan(cue.startMs);
    expect(mocks.discardRecording).toHaveBeenCalledWith("/tmp/dictation.wav");
  });

  it("transcribes and inserts what was recorded when the microphone fails mid-dictation", async () => {
    mocks.stopRecording.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: {
          filePath: "/tmp/dictation.wav",
          durationMs: 1_000,
          transcript: null,
          interrupted: true,
        },
      };
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    await act(async () => {
      mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
        type: "interrupted",
      });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.runBatch).toHaveBeenCalledWith(
      "/tmp/dictation.wav",
      expect.anything(),
    );
    expect(toast.warning).toHaveBeenCalledWith(expect.any(String));
  });

  it("keeps the microphone open only while Keep microphone ready is on", async () => {
    mocks.settings.dictation_warm_microphone = true;
    mocks.settings.microphone_device = "USB microphone";
    mocks.checkPermission.mockResolvedValue({
      status: "ok",
      data: "authorized",
    });
    const view = render(<DictationLifecycle />);
    await waitFor(() =>
      expect(mocks.setWarmMicrophone).toHaveBeenCalledWith(
        true,
        "USB microphone",
        true,
      ),
    );
    view.unmount();
    await waitFor(() =>
      expect(mocks.setWarmMicrophone).toHaveBeenLastCalledWith(
        false,
        null,
        true,
      ),
    );
  });

  it("opens the microphone kept ready once macOS allows access, without asking for it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      mocks.settings.dictation_warm_microphone = true;
      mocks.checkPermission.mockResolvedValue({
        status: "ok",
        data: "notDetermined",
      });
      render(<DictationLifecycle />);
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(mocks.setWarmMicrophone).not.toHaveBeenCalled();
      mocks.checkPermission.mockResolvedValue({
        status: "ok",
        data: "authorized",
      });
      await act(() => vi.advanceTimersByTimeAsync(3_000));
      await waitFor(() =>
        expect(mocks.setWarmMicrophone).toHaveBeenCalledWith(true, null, true),
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows the HUD before the microphone opens and tells it how the dictation ends, with a failure's reason but never its error text", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.hud.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.startSystemRecording.mock.invocationCallOrder[0]!,
    );
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() =>
      expect(mocks.hud.mock.calls.map(([event]) => event.type)).toEqual([
        "started",
        "processing",
        "completed",
      ]),
    );

    mocks.hud.mockClear();
    mocks.runBatch.mockRejectedValueOnce(new Error("Network unavailable"));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() =>
      expect(mocks.hud).toHaveBeenLastCalledWith({
        type: "failed",
        reason: "Couldn't transcribe",
      }),
    );

    mocks.hud.mockClear();
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "cancelled" } });
    });
    await waitFor(() =>
      expect(mocks.hud).toHaveBeenLastCalledWith({ type: "cancelled" }),
    );
  });

  it("silences the next dictation's cues as soon as sounds are turned off, without restarting dictation", async () => {
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    const dictate = async (count: number) => {
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed" } });
      });
      await act(async () => {
        mocks.listener?.({ payload: { type: "released" } });
      });
      await waitFor(() =>
        expect(mocks.insertText).toHaveBeenCalledTimes(count),
      );
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("idle"),
      );
    };
    await dictate(1);
    expect(mocks.play.mock.calls).toEqual([
      ["librelog", "start", 1],
      ["librelog", "stop", 1],
    ]);

    mocks.play.mockClear();
    mocks.settings.dictation_sounds = false;
    view.rerender(<DictationLifecycle />);
    await dictate(2);
    expect(mocks.play).not.toHaveBeenCalled();
  });

  it("plays the chosen set's cancel and error sounds at the chosen volume when a dictation ends that way, but no error sound when nothing was heard", async () => {
    mocks.settings.dictation_sound_set = "wood";
    mocks.settings.dictation_sound_volume = 40;
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "cancelled" } });
    });
    await waitFor(() =>
      expect(mocks.play).toHaveBeenLastCalledWith("wood", "cancel", 0.4),
    );

    mocks.runBatch.mockImplementationOnce(hears(""));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalledTimes(1));
    expect(mocks.play).toHaveBeenLastCalledWith("wood", "stop", 0.4);
    expect(mocks.insertText).not.toHaveBeenCalled();

    mocks.insertText.mockResolvedValueOnce({
      status: "error",
      error: "Focus changed",
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() =>
      expect(mocks.play).toHaveBeenLastCalledWith("wood", "error", 0.4),
    );
  });

  it("still dictates when the HUD cannot show, since the indicator is only a cue", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    mocks.hud.mockResolvedValue({ status: "error", error: "no panel" });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.startSystemRecording).toHaveBeenCalled();
    expect(useDictationStatus.getState().error).toBeNull();
    expect(logged).toHaveBeenCalledWith(
      expect.stringMatching(/indicator/u),
      "no panel",
    );
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    logged.mockRestore();
  });

  it("starts the HUD where the settings put it, read at each press", async () => {
    mocks.settings.dictation_hud_position = "bottom";
    mocks.settings.dictation_hud_bottom_gap = 120;
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.hud).toHaveBeenCalledWith({
      type: "started",
      position: "bottom",
      followPointer: false,
      bottomGap: 120,
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "cancelled" } });
    });

    mocks.hud.mockClear();
    mocks.platform = "windows";
    mocks.settings.dictation_hud_position = "notch";
    mocks.settings.dictation_hud_follow_pointer = true;
    view.rerender(<DictationLifecycle />);
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.hud).toHaveBeenCalledWith({
      type: "started",
      position: "top",
      followPointer: true,
      bottomGap: 120,
    });
  });

  it("reuses the finalized live transcript even when preview display is disabled", async () => {
    mocks.settings.dictation_live_preview = false;
    mocks.connection = {
      provider: "wisprflow",
      model: "flow",
      apiKey: "test",
      baseUrl: "https://platform-api.wisprflow.ai",
    };
    mocks.stopRecording.mockResolvedValue({
      status: "ok",
      data: { filePath: "/tmp/dictation.wav", transcript: "Finished live." },
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
      expect.objectContaining({ provider: "wisprflow" }),
    );
    const channel = mocks.startSystemRecording.mock.calls[0]![3];
    await act(async () => {
      channel.onmessage({
        type: "transcript",
        text: "Hidden",
        partial: "words",
      });
      channel.onmessage({ type: "previewUnavailable" });
    });
    expect(mocks.hud).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "preview" }),
    );
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() =>
      expect(mocks.insertText).toHaveBeenCalledWith("Finished live."),
    );
    expect(mocks.runBatch).not.toHaveBeenCalled();
    expect(mocks.discardRecording).toHaveBeenCalledWith("/tmp/dictation.wav");
  });

  it("transcribes a long dictation to an on-device model in pieces while it records, and uses their text", async () => {
    mocks.connection = {
      provider: "gguf",
      model: "gguf-parakeet-tdt-0.6b-v3",
      apiKey: "",
      baseUrl: "http://127.0.0.1:1234/v1",
    };
    mocks.stopRecording.mockResolvedValue({
      status: "ok",
      data: { filePath: "/tmp/dictation.wav", transcript: "Pieces joined." },
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    const call = mocks.startSystemRecording.mock.calls[0]!;
    expect(call[2]).toBeNull();
    expect(call[7]).toEqual(
      expect.objectContaining({ baseUrl: "http://127.0.0.1:1234/v1" }),
    );
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() =>
      expect(mocks.insertText).toHaveBeenCalledWith("Pieces joined."),
    );
    expect(mocks.runBatch).not.toHaveBeenCalled();
  });

  it("transcribes the whole recording with the names on screen instead of the live transcript, which never heard them", async () => {
    mocks.settings.dictation_screen_vocabulary = true;
    mocks.connection = {
      provider: "wisprflow",
      model: "flow",
      apiKey: "test",
      baseUrl: "https://platform-api.wisprflow.ai",
    };
    mocks.readDictationField.mockResolvedValue({
      text: null,
      selection: null,
      fingerprint: null,
      context: {
        operationId: "op",
        capturedAtMs: 0,
        before: null,
        screen: "PostHog",
        terms: ["PostHog", "Qwen3"],
      },
    });
    mocks.rankDictationTerms.mockImplementation(
      async ({ contextTerms }: { contextTerms: string[] }) => contextTerms,
    );
    mocks.stopRecording.mockResolvedValue({
      status: "ok",
      data: { filePath: "/tmp/dictation.wav", transcript: "Post hog live." },
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    expect(mocks.readDictationField).toHaveBeenCalledWith(
      expect.objectContaining({ context: true }),
    );
    await shortcut("released");
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.runBatch).toHaveBeenCalledWith(
      "/tmp/dictation.wav",
      expect.objectContaining({ keywords: ["PostHog", "Qwen3"] }),
    );
  });

  it("aborts and removes shortcuts when dictation is disabled during recording", async () => {
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    mocks.settings.dictation_enabled = false;
    view.rerender(<DictationLifecycle />);
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith([], []),
    );
    expect(mocks.cancelRecording).toHaveBeenCalledWith(
      expect.stringMatching(/^system-dictation-/u),
    );
    expect(mocks.insertText).not.toHaveBeenCalled();
    expect(useDictationStatus.getState().lastTranscript).toBe("");
  });

  it("reports missing microphone permission without capturing a target or audio", async () => {
    mocks.checkPermission.mockResolvedValue({ status: "ok", data: "denied" });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.hud).not.toHaveBeenCalled();
    expect(mocks.checkInsertion).not.toHaveBeenCalled();
    expect(mocks.startSystemRecording).not.toHaveBeenCalled();
    expect(useDictationStatus.getState().error).toMatch(
      /microphone permission/u,
    );
  });

  it("holds the local model only once the start can no longer fail before the microphone, and releases it if the microphone fails", async () => {
    mocks.connection = {
      provider: "soniqo",
      model: "soniqo-parakeet-batch",
      apiKey: "",
      baseUrl: "http://127.0.0.1:50060",
    };
    mocks.checkInsertion.mockResolvedValueOnce({
      status: "error",
      error: "No text field is focused.",
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.holdLocalModel).not.toHaveBeenCalled();

    mocks.startSystemRecording.mockResolvedValueOnce({
      status: "error",
      error: "microphone unavailable",
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.holdLocalModel).toHaveBeenCalledTimes(1);
    expect(mocks.holdLocalModel.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.startSystemRecording.mock.invocationCallOrder[0]!,
    );
    expect(mocks.releaseModel).toHaveBeenCalled();
  });

  it.each(["windows", "linux"])(
    "opens the selected microphone on %s without probing a potentially missing default device",
    async (platform) => {
      mocks.platform = platform;
      mocks.settings.microphone_device = "USB microphone";
      mocks.checkPermission.mockResolvedValue({ status: "ok", data: "denied" });
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed" } });
      });
      expect(mocks.checkPermission).not.toHaveBeenCalled();
      expect(mocks.startSystemRecording).toHaveBeenCalledWith(
        "USB microphone",
        expect.stringMatching(/^system-dictation-/u),
        null,
        expect.anything(),
        expect.anything(),
        {
          pressedAtMs: expect.any(Number),
          startCue: expect.anything(),
        },
        true,
        null,
        null,
      );
    },
  );
  it("shows live words without inserting until finish, then ignores stale preview updates", async () => {
    mocks.settings.dictation_live_preview = true;
    mocks.connection = {
      provider: "deepgram",
      model: "nova-3",
      apiKey: "test",
      baseUrl: "https://api.deepgram.com",
    };
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    const channel = mocks.startSystemRecording.mock.calls[0]![3];
    expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
      expect.objectContaining({ provider: "deepgram", apiKey: "test" }),
    );
    await act(async () => {
      channel.onmessage({
        type: "transcript",
        text: "Hello",
        partial: "there",
      });
    });
    expect(mocks.hud).toHaveBeenLastCalledWith({
      type: "preview",
      stable: "Hello",
      tentative: " there",
    });
    expect(mocks.insertText).not.toHaveBeenCalled();
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    await act(async () => {
      channel.onmessage({ type: "transcript", text: "Stale", partial: "" });
    });
    expect(mocks.hud).toHaveBeenLastCalledWith({ type: "completed" });
    expect(useDictationStatus.getState().lastTranscript).toBe("Hello");
  });

  it("drops preview updates after cancellation and does not transcribe or insert", async () => {
    mocks.settings.dictation_live_preview = true;
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    const channel = mocks.startSystemRecording.mock.calls[0]![3];
    await act(async () => {
      useDictationStatus.getState().cancel?.();
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    await act(async () => {
      channel.onmessage({
        type: "transcript",
        text: "Cancelled speech",
        partial: "",
      });
    });
    expect(mocks.hud).toHaveBeenLastCalledWith({ type: "cancelled" });
    expect(mocks.runBatch).not.toHaveBeenCalled();
    expect(mocks.insertText).not.toHaveBeenCalled();
  });
  const shortcut = async (type: string) => {
    await act(async () => {
      mocks.listener?.({ payload: { type, source: 0 } });
    });
  };
  const holdFirstTranscription = () => {
    let finish!: () => void;
    mocks.runBatch.mockImplementationOnce(async (_path, options) => {
      await new Promise<void>((resolve) => {
        finish = resolve;
        options.signal.addEventListener("abort", resolve);
      });
      options.handlePersist([{ text: "First.", start_ms: 0 }]);
      return USED;
    });
    return () => act(async () => finish());
  };

  it("dictates again while the last dictation transcribes, taking Escape only during each capture and inserting in order", async () => {
    const finishFirst = holdFirstTranscription();
    mocks.runBatch.mockImplementationOnce(hears("Second."));
    for (const filePath of ["/tmp/1.wav", "/tmp/2.wav"])
      mocks.stopRecording.mockImplementationOnce(async () => {
        endCapture();
        return { status: "ok", data: { filePath, durationMs: 1_000 } };
      });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() =>
      expect(mocks.setActive).toHaveBeenLastCalledWith(false, true),
    );
    expect(useDictationStatus.getState()).toMatchObject({
      phase: "transcribing",
      capturing: false,
      pending: 1,
    });
    await shortcut("pressed");
    await waitFor(() =>
      expect(useDictationStatus.getState()).toMatchObject({
        phase: "recording",
        capturing: true,
        pending: 1,
      }),
    );
    await waitFor(() =>
      expect(mocks.setActive).toHaveBeenLastCalledWith(true, true),
    );
    await shortcut("released");
    await finishFirst();
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.insertText.mock.calls).toEqual([["First."], ["Second."]]);
    expect(mocks.hud.mock.calls.map(([event]) => event.type)).toEqual([
      "started",
      "processing",
      "started",
      "processing",
      "completed",
    ]);
    expect(mocks.discardRecording.mock.calls).toEqual([
      ["/tmp/1.wav"],
      ["/tmp/2.wav"],
    ]);
  });

  it("cancels only the new capture when Escape is pressed while an earlier dictation transcribes", async () => {
    const finishFirst = holdFirstTranscription();
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await shortcut("pressed");
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    await shortcut("cancelled");
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("transcribing"),
    );
    expect(mocks.cancelRecording).toHaveBeenCalledOnce();
    await finishFirst();
    await waitFor(() =>
      expect(mocks.insertText).toHaveBeenCalledWith("First."),
    );
    expect(mocks.hud.mock.calls.map(([event]) => event.type)).toEqual([
      "started",
      "processing",
      "started",
      "processing",
      "completed",
    ]);
  });

  // Escape did nothing once the shortcut was released.
  it("cancels a dictation being transcribed with Escape, types nothing and keeps its audio to retry", async () => {
    const finishFirst = holdFirstTranscription();
    mocks.recordDictation.mockResolvedValue({ audioKept: true });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() =>
      expect(mocks.setProcessing).toHaveBeenLastCalledWith(true),
    );
    await shortcut("cancelled");
    await waitFor(() =>
      expect(mocks.setProcessing).toHaveBeenLastCalledWith(false),
    );
    await finishFirst();
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.insertText).not.toHaveBeenCalled();
    expect(mocks.recordDictation).toHaveBeenCalledWith(
      expect.objectContaining({
        cancelled: true,
        audioPath: "/tmp/dictation.wav",
      }),
    );
    expect(mocks.discardRecording).not.toHaveBeenCalled();
    expect(mocks.hud).toHaveBeenLastCalledWith({ type: "cancelled" });
  });

  /** A long dictation's first cancel press asks for a second; it must not discard. */
  it("keeps recording and shows the notice when a cancel asks for a second press", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    await shortcut("cancelAsked");
    await waitFor(() =>
      expect(mocks.hud).toHaveBeenLastCalledWith(
        expect.objectContaining({ type: "notice" }),
      ),
    );
    expect(mocks.cancelRecording).not.toHaveBeenCalled();
    expect(useDictationStatus.getState().phase).toBe("recording");
    await shortcut("cancelled");
    await waitFor(() => expect(mocks.cancelRecording).toHaveBeenCalledOnce());
  });

  it("releases the shortcuts while paused, cancelling only the capture in progress", async () => {
    const finishFirst = holdFirstTranscription();
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await shortcut("pressed");
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("recording"),
    );
    act(() => useDictationStatus.setState({ shortcutsPaused: true }));
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith([], []),
    );
    expect(mocks.cancelRecording).toHaveBeenCalledOnce();
    await finishFirst();
    await waitFor(() =>
      expect(mocks.insertText).toHaveBeenCalledWith("First."),
    );
    act(() => useDictationStatus.setState({ shortcutsPaused: false }));
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith(
        [{ shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" }],
        ["Escape"],
      ),
    );
  });

  it("still inserts and records a dictation waiting to be transcribed when the shortcuts change", async () => {
    const finishFirst = holdFirstTranscription();
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.runBatch).toHaveBeenCalled());
    mocks.settings.dictation_shortcuts = ["Control+Alt+Space", "Fn"];
    view.rerender(<DictationLifecycle />);
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith(
        [
          { shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" },
          { shortcut: "Fn", mode: "holdOrDoubleTap" },
        ],
        ["Escape"],
      ),
    );
    await finishFirst();
    await waitFor(() =>
      expect(mocks.recordDictation).toHaveBeenCalledWith(
        expect.objectContaining({ finalText: "First.", inserted: true }),
      ),
    );
    expect(mocks.insertText).toHaveBeenCalledWith("First.");
  });

  it("holds a ready dictation while a shortcut is recorded, so its paste never lands in Settings", async () => {
    const finishFirst = holdFirstTranscription();
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.runBatch).toHaveBeenCalled());
    act(() => useDictationStatus.setState({ capturingShortcut: true }));
    await finishFirst();
    await waitFor(() =>
      expect(mocks.configure).toHaveBeenLastCalledWith([], []),
    );
    expect(mocks.insertText).not.toHaveBeenCalled();
    act(() => useDictationStatus.setState({ capturingShortcut: false }));
    await waitFor(() =>
      expect(mocks.insertText).toHaveBeenCalledWith("First."),
    );
  });

  it("records without a live connection to a self-hosted server while an earlier dictation is still transcribing", async () => {
    mocks.settings.dictation_live_preview = true;
    mocks.connection = {
      provider: "soniqo",
      model: "soniqo-parakeet-streaming",
      apiKey: "",
      baseUrl: "http://127.0.0.1:1234",
    };
    const finishFirst = holdFirstTranscription();
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await shortcut("pressed");
    expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
      expect.objectContaining({ baseUrl: "http://127.0.0.1:1234" }),
    );
    expect(mocks.startSystemRecording.mock.calls[1]![2]).toBeNull();
    await finishFirst();
  });

  it("streams the live preview to the selected local server", async () => {
    mocks.settings.dictation_live_preview = true;
    mocks.connection = {
      provider: "soniqo",
      model: "soniqo-parakeet-streaming",
      apiKey: "",
      baseUrl: "http://127.0.0.1:1234",
    };
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed" } });
    });
    expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
      expect.objectContaining({ baseUrl: "http://127.0.0.1:1234", apiKey: "" }),
    );
  });
  it("ends a hands-free dictation on its stop phrase and refines it without the phrase, then signs it", async () => {
    Object.assign(mocks.settings, {
      dictation_hands_free: true,
      dictation_stop_phrase: true,
      dictation_stop_phrase_text: "",
      dictation_signature: true,
      dictation_signature_text: "Sent by voice",
      ai_language: "en",
    });
    mocks.connection = {
      provider: "deepgram",
      model: "nova-3",
      apiKey: "key",
      baseUrl: "https://api.deepgram.com",
    };
    mocks.stopRecording.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: {
          filePath: "/tmp/dictation.wav",
          durationMs: 1_000,
          transcript: "We ship Friday. Stop dictation.",
        },
      };
    });
    mocks.prepareDictationRefinement.mockResolvedValue({
      type: "done",
      outcome: { type: "raw", text: "We ship Friday.", reason: "cleanupOff" },
    });
    mocks.dictationOutputWantsClipboard.mockResolvedValue(false);
    mocks.finishDictationOutput.mockImplementation(
      async (text: string, rules: { signature: string }) =>
        `${text}\n${rules.signature}`,
    );
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      const stopPhrase = { phrase: null, languages: ["en"] };
      expect(mocks.startSystemRecording.mock.lastCall?.[2]).toEqual(
        expect.objectContaining({ stopPhrase }),
      );
      await act(async () => {
        mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
          type: "stopPhrase",
        });
      });
      await waitFor(() =>
        expect(mocks.insertText).toHaveBeenCalledWith(
          "We ship Friday.\nSent by voice",
        ),
      );
      expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
        expect.objectContaining({ text: "We ship Friday.", stopPhrase: null }),
      );
      expect(mocks.finishDictationOutput).toHaveBeenCalledWith(
        "We ship Friday.",
        { signature: "Sent by voice", clipboardPhrase: null },
        null,
      );
    } finally {
      for (const key of [
        "dictation_stop_phrase",
        "dictation_stop_phrase_text",
        "dictation_signature",
        "dictation_signature_text",
        "ai_language",
      ])
        delete mocks.settings[key];
      mocks.settings.dictation_hands_free = false;
    }
  });
  it("ends a hold-or-double-tap dictation on its stop phrase only once a double tap locked it", async () => {
    Object.assign(mocks.settings, {
      dictation_shortcut_modes: ["holdOrDoubleTap"],
      dictation_stop_phrase: true,
      dictation_stop_phrase_text: "",
      ai_language: "en",
    });
    mocks.connection = {
      provider: "deepgram",
      model: "nova-3",
      apiKey: "key",
      baseUrl: "https://api.deepgram.com",
    };
    const heard = () =>
      act(async () => {
        mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
          type: "stopPhrase",
        });
      });
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      await heard();
      expect(mocks.stopRecording).not.toHaveBeenCalled();
      await shortcut("handsFree");
      await heard();
      await waitFor(() => expect(mocks.stopRecording).toHaveBeenCalled());
    } finally {
      for (const key of [
        "dictation_stop_phrase",
        "dictation_stop_phrase_text",
        "ai_language",
      ])
        delete mocks.settings[key];
      mocks.settings.dictation_shortcut_modes = [];
    }
  });
  it("ends a hold-or-double-tap dictation on its stop phrase when the double tap locked it while it was still starting", async () => {
    Object.assign(mocks.settings, {
      dictation_shortcut_modes: ["holdOrDoubleTap"],
      dictation_stop_phrase: true,
      dictation_stop_phrase_text: "",
      ai_language: "en",
    });
    mocks.connection = {
      provider: "deepgram",
      model: "nova-3",
      apiKey: "key",
      baseUrl: "https://api.deepgram.com",
    };
    let insertable!: () => void;
    mocks.checkInsertion.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          insertable = () => resolve({ status: "ok", data: null });
        }),
    );
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await shortcut("released");
      await shortcut("pressed");
      await shortcut("handsFree");
      await act(async () => insertable());
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      await act(async () => {
        mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
          type: "stopPhrase",
        });
      });
      await waitFor(() => expect(mocks.stopRecording).toHaveBeenCalled());
    } finally {
      for (const key of [
        "dictation_stop_phrase",
        "dictation_stop_phrase_text",
        "ai_language",
      ])
        delete mocks.settings[key];
      mocks.settings.dictation_shortcut_modes = [];
    }
  });

  it("ends a dictation without processing on its stop phrase without typing the phrase", async () => {
    Object.assign(mocks.settings, {
      dictation_raw_shortcut: "Control+Alt+KeyR",
      dictation_shortcut_modes: ["tap"],
      dictation_stop_phrase: true,
      dictation_stop_phrase_text: "",
      ai_language: "en",
    });
    mocks.connection = {
      provider: "deepgram",
      model: "nova-3",
      apiKey: "key",
      baseUrl: "https://api.deepgram.com",
    };
    mocks.stopRecording.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: {
          filePath: "/tmp/dictation.wav",
          durationMs: 1_000,
          transcript: "We ship Friday. Stop dictation.",
        },
      };
    });
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed", source: 1 } });
      });
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      await act(async () => {
        mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
          type: "stopPhrase",
        });
      });
      await waitFor(() =>
        expect(mocks.insertText).toHaveBeenCalledWith("We ship Friday."),
      );
      expect(mocks.prepareDictationRefinement).not.toHaveBeenCalled();
    } finally {
      for (const key of [
        "dictation_stop_phrase",
        "dictation_stop_phrase_text",
        "ai_language",
      ])
        delete mocks.settings[key];
      mocks.settings.dictation_raw_shortcut = "";
      mocks.settings.dictation_shortcut_modes = [];
    }
  });

  /** One Tap press didn't stop it, and the cancel shortcut wasn't taken for it. */
  it("tells the shortcuts a dictation the CLI started is no shortcut's", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      useDictationStatus.getState().control?.run("start");
    });
    await waitFor(() =>
      expect(mocks.setActive).toHaveBeenLastCalledWith(true, false),
    );
    await shortcut("released");
    await waitFor(() =>
      expect(mocks.setActive).toHaveBeenLastCalledWith(false, false),
    );
    await shortcut("pressed");
    await waitFor(() =>
      expect(mocks.setActive).toHaveBeenLastCalledWith(true, true),
    );
  });

  it("dictates in the active preset's language instead of the spoken languages", async () => {
    mocks.settings.dictation_live_preview = true;
    mocks.settings.spoken_languages = ["en"];
    mocks.settings.current_stt_provider = "soniqo";
    mocks.settings.current_stt_model = "soniqo-parakeet-streaming";
    mocks.settings.dictation_preset_active = "pt";
    mocks.settings.dictation_presets = JSON.stringify([
      {
        id: "pt",
        language: "pt",
        provider: "soniqo",
        model: "soniqo-parakeet-streaming",
        modelLabel: "Parakeet",
      },
    ]);
    mocks.connection = {
      provider: "soniqo",
      model: "soniqo-parakeet-streaming",
      apiKey: "",
      baseUrl: "https://stt.example.com",
    };
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    expect(mocks.startSystemRecording.mock.calls[0]![2]).toEqual(
      expect.objectContaining({
        params: expect.objectContaining({ languages: ["pt"] }),
      }),
    );
    endCapture();
    await shortcut("released");
    await waitFor(() =>
      expect(mocks.runBatch).toHaveBeenCalledWith(
        "/tmp/dictation.wav",
        expect.objectContaining({ languages: ["pt"] }),
      ),
    );
  });

  it("sends the ranked dictionary to batch transcription, misheard spellings only to refinement, and weighs the terms once inserted", async () => {
    mocks.settings.personalization_dictionary_terms = ["Librelog"];
    mocks.vocabulary = [{ term: "Librelog", soundsLike: ["libre log"] }];
    mocks.settings.personalization_dictionary_replacements = [
      { from: "work mail", to: "me@example.com" },
    ];
    mocks.settings.dictation_learning = true;
    mocks.settings.dictation_term_weights = "weights";
    mocks.rankDictationTerms.mockResolvedValue(["Librelog", "me@example.com"]);
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalledWith("Hello"));
    expect(mocks.rankDictationTerms).toHaveBeenCalledWith(
      expect.objectContaining({
        dictionary: ["Librelog"],
        replacements: [{ from: "work mail", to: "me@example.com" }],
        weights: "weights",
      }),
    );
    expect(mocks.runBatch).toHaveBeenCalledWith(
      "/tmp/dictation.wav",
      expect.objectContaining({ keywords: ["Librelog", "me@example.com"] }),
    );
    expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
      expect.objectContaining({
        vocabulary: [{ term: "Librelog", soundsLike: ["libre log"] }],
      }),
    );
    await waitFor(() =>
      expect(mocks.recordUsedTerms).toHaveBeenCalledWith("Hello"),
    );
  });

  it("records each dictation with the app it went to and what transcribed it, leaving audio the history kept", async () => {
    mocks.recordDictation.mockResolvedValue({ audioKept: true });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
    expect(mocks.frontmostApp.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.hud.mock.invocationCallOrder[0]!,
    );
    expect(mocks.recordDictation).toHaveBeenCalledWith(
      expect.objectContaining({
        targetApp: { name: "Notes", id: "com.apple.Notes" },
        provider: "deepgram",
        model: "nova-3",
        language: "en",
        finalText: "Hello",
        inserted: true,
        audioPath: "/tmp/dictation.wav",
      }),
    );
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.discardRecording).not.toHaveBeenCalled();
  });

  it("rewrites the selection by voice only over the selection it read, keeping the spoken instruction as raw text", async () => {
    mocks.settings.dictation_voice_edit = true;
    mocks.settings.dictation_context_exclusions = { apps: [], websites: [] };
    mocks.model = new MockLanguageModelV3({
      doGenerate: async () => ({
        content: [{ type: "text", text: "Ship it Friday." }],
        finishReason: { unified: "stop", raw: "stop" },
        usage: {
          inputTokens: {
            total: 4,
            noCache: 4,
            cacheRead: 0,
            cacheWrite: 0,
          },
          outputTokens: { total: 2, text: 2, reasoning: 0 },
        },
        warnings: [],
      }),
    });
    mocks.readDictationField.mockResolvedValue({
      text: { before: "", selected: "Ship it Monday.", after: "" },
      selection: "Ship it Monday.",
      fingerprint: "field-1",
      context: null,
    });
    mocks.prepareDictationRefinement.mockImplementation(
      async (request: { text: string; selection: string | null }) => ({
        type: "ask",
        call: { system: "rules", prompt: request.text, deadlineMs: 5_000 },
        pending: {
          kind: "edit",
          raw: request.text,
          selection: request.selection,
          before: null,
          instructed: false,
          replacements: [],
        },
      }),
    );
    mocks.resolveDictationRefinement.mockImplementation(
      async (_pending: unknown, reply: { type: string; text?: string }) =>
        reply.type === "text"
          ? { type: "edited", text: reply.text }
          : { type: "editFailed", reason: reply.type },
    );
    mocks.runBatch.mockImplementation(hears("Make it Friday"));
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
    expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
      expect.objectContaining({ selection: "Ship it Monday." }),
    );
    expect(mocks.insertDictation).toHaveBeenCalledWith(
      "Ship it Friday.",
      { type: "replaceSelection", fingerprint: "field-1" },
      { apps: [], websites: [] },
    );
    expect(mocks.recordDictation).toHaveBeenCalledWith(
      expect.objectContaining({
        rawText: "Make it Friday",
        finalText: "Ship it Friday.",
        inserted: true,
      }),
    );
  });

  it("cleans up on the model chosen for dictation with the person's instructions and deadline", async () => {
    const selected = vi.fn();
    mocks.model = new MockLanguageModelV3({ doGenerate: selected });
    mocks.cleanupModel = new MockLanguageModelV3({
      doGenerate: async () => ({
        content: [{ type: "text", text: "hello there." }],
        finishReason: { unified: "stop", raw: "stop" },
        usage: {
          inputTokens: { total: 4, noCache: 4, cacheRead: 0, cacheWrite: 0 },
          outputTokens: { total: 2, text: 2, reasoning: 0 },
        },
        warnings: [],
      }),
    });
    Object.assign(mocks.settings, {
      dictation_cleanup: true,
      dictation_cleanup_instructions: "  Write in lowercase.  ",
      dictation_cleanup_deadline_seconds: 10,
    });
    mocks.prepareDictationRefinement.mockImplementation(
      async (request: { text: string; deadlineMs: number }) => ({
        type: "ask",
        call: {
          system: "rules",
          prompt: request.text,
          deadlineMs: request.deadlineMs,
        },
        pending: {
          kind: "cleanup",
          raw: request.text,
          selection: null,
          before: null,
          instructed: true,
          replacements: [],
        },
      }),
    );
    mocks.resolveDictationRefinement.mockImplementation(
      async (
        pending: { raw: string },
        reply: { type: string; text?: string },
      ) =>
        reply.type === "text"
          ? { type: "cleaned", text: reply.text }
          : { type: "raw", text: pending.raw, reason: reply.type },
    );
    mocks.runBatch.mockImplementation(hears("um hello there"));
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await shortcut("released");
      await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
      expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
        expect.objectContaining({
          instructions: "Write in lowercase.",
          deadlineMs: 10_000,
        }),
      );
      expect(mocks.recordDictation).toHaveBeenCalledWith(
        expect.objectContaining({ finalText: "hello there.", inserted: true }),
      );
      expect(selected).not.toHaveBeenCalled();
    } finally {
      for (const key of [
        "dictation_cleanup",
        "dictation_cleanup_instructions",
        "dictation_cleanup_deadline_seconds",
      ]) {
        delete mocks.settings[key];
      }
    }
  });

  it("types over the selection as said without a model, and keeps a failed voice edit's instruction from being the text", async () => {
    mocks.settings.dictation_voice_edit = true;
    mocks.readDictationField.mockResolvedValue({
      text: { before: "", selected: "Ship it Monday.", after: "" },
      selection: "Ship it Monday.",
      fingerprint: "field-1",
      context: null,
    });
    mocks.runBatch.mockImplementation(hears("Make it Friday"));
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
    expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
      expect.objectContaining({ selection: null }),
    );
    expect(mocks.insertDictation.mock.calls[0]?.slice(0, 2)).toEqual([
      "Make it Friday",
      { type: "fit" },
    ]);

    mocks.recordDictation.mockClear();
    mocks.insertDictation.mockClear();
    mocks.model = new MockLanguageModelV3();
    view.rerender(<DictationLifecycle />);
    mocks.prepareDictationRefinement.mockResolvedValue({
      type: "done",
      outcome: { type: "editFailed", reason: "tooLong" },
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
    expect(mocks.insertDictation).not.toHaveBeenCalled();
    expect(mocks.recordDictation).toHaveBeenCalledWith(
      expect.objectContaining({
        rawText: "Make it Friday",
        finalText: "",
        inserted: false,
      }),
    );
  });

  it("applies the spoken commands turned on, in the dictated languages, with no model call", async () => {
    const doGenerate = vi.fn();
    mocks.model = new MockLanguageModelV3({ doGenerate });
    Object.assign(mocks.settings, {
      ai_language: "en",
      spoken_languages: ["pt-BR"],
      dictation_cleanup: false,
      dictation_remove_fillers: true,
      dictation_spoken_formatting: true,
      dictation_spoken_symbols: false,
    });
    mocks.prepareDictationRefinement.mockResolvedValue({
      type: "done",
      outcome: { type: "raw", text: "Eu acho.\nTchau", reason: "cleanupOff" },
    });
    mocks.runBatch.mockImplementation(hears("É... eu acho. Nova linha. Tchau"));
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await shortcut("released");
      await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
      expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
        expect.objectContaining({
          text: "É... eu acho. Nova linha. Tchau",
          policy: expect.objectContaining({
            cleanup: false,
            voiceEdit: false,
            neutral: false,
          }),
          spoken: expect.objectContaining({
            languages: ["en", "pt-BR"],
            fillers: true,
            formatting: true,
            symbols: false,
            symbolTrigger: null,
          }),
        }),
      );
      expect(mocks.recordDictation).toHaveBeenCalledWith(
        expect.objectContaining({
          finalText: "Eu acho.\nTchau",
          inserted: true,
        }),
      );
      expect(doGenerate).not.toHaveBeenCalled();
    } finally {
      for (const key of [
        "ai_language",
        "spoken_languages",
        "dictation_cleanup",
        "dictation_remove_fillers",
        "dictation_spoken_formatting",
        "dictation_spoken_symbols",
      ]) {
        delete mocks.settings[key];
      }
    }
  });

  it("applies the spoken commands in the active preset's language", async () => {
    Object.assign(mocks.settings, {
      ai_language: "en",
      spoken_languages: ["en"],
      dictation_cleanup: false,
      dictation_remove_fillers: true,
      dictation_preset_active: "pt",
      current_stt_provider: "deepgram",
      current_stt_model: "nova-3",
      dictation_presets: JSON.stringify([
        {
          id: "pt",
          language: "pt",
          provider: "deepgram",
          model: "nova-3",
          modelLabel: "Nova 3",
        },
      ]),
    });
    mocks.prepareDictationRefinement.mockResolvedValue({
      type: "done",
      outcome: { type: "raw", text: "Eu quero um café", reason: "cleanupOff" },
    });
    mocks.runBatch.mockImplementation(hears("Eu quero um café"));
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await shortcut("released");
      await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
      expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
        expect.objectContaining({
          text: "Eu quero um café",
          spoken: expect.objectContaining({ languages: ["pt"], fillers: true }),
        }),
      );
    } finally {
      for (const key of [
        "ai_language",
        "spoken_languages",
        "dictation_cleanup",
        "dictation_remove_fillers",
        "dictation_preset_active",
        "current_stt_provider",
        "current_stt_model",
      ]) {
        delete mocks.settings[key];
      }
    }
  });

  it("keeps a cancelled dictation out of the history even when its text was ready", async () => {
    const finishFirst = holdFirstTranscription();
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await shortcut("pressed");
    await finishFirst();
    await act(async () => {
      useDictationStatus.getState().cancel?.();
    });
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.insertText).not.toHaveBeenCalled();
    expect(mocks.recordDictation).not.toHaveBeenCalled();
    expect(mocks.discardRecording).toHaveBeenCalledWith("/tmp/dictation.wav");
  });

  it("leaves the text on the clipboard only after its insertion settles, failed ones included", async () => {
    let fail!: () => void;
    mocks.insertText.mockReturnValueOnce(
      new Promise((resolve) => {
        fail = () => resolve({ status: "error", error: "Focus changed" });
      }),
    );
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalled());
    expect(mocks.keepOnClipboard).not.toHaveBeenCalled();
    await act(async () => fail());
    await waitFor(() =>
      expect(mocks.keepOnClipboard).toHaveBeenCalledWith("Hello"),
    );
  });

  it("copy only leaves the dictation on the clipboard, needs no field and says it was copied", async () => {
    mocks.settings.dictation_output_mode = "copy";
    mocks.checkInsertion.mockResolvedValue({
      status: "error",
      error: "Focus an editable text field before dictating.",
    });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() =>
      expect(mocks.copyDictation).toHaveBeenCalledWith("Hello"),
    );
    await waitFor(() =>
      expect(mocks.hud).toHaveBeenLastCalledWith({
        type: "copied",
        label: expect.any(String),
      }),
    );
    expect(mocks.insertText).not.toHaveBeenCalled();
    expect(mocks.recordDictation).toHaveBeenCalledWith(
      expect.objectContaining({ finalText: "Hello", inserted: true }),
    );
  });

  // In a canvas editor the words typed live can't be read back: once someone
  // types among them, inserting the whole text again would say it twice.
  it.each([
    { ended: { placed: true, rest: null }, inserted: [] },
    { ended: { placed: false, rest: " there." }, inserted: [" there."] },
    {
      ended: { placed: false, rest: "Hello there." },
      inserted: ["Hello there."],
    },
  ])(
    "types live on macOS and then inserts only what is missing: $inserted",
    async ({ ended, inserted }) => {
      mocks.settings.dictation_live_preview = true;
      mocks.settings.dictation_live_typing_canvas = true;
      mocks.connection = {
        provider: "deepgram",
        model: "nova-3",
        apiKey: "test",
        baseUrl: "https://api.deepgram.com",
      };
      mocks.typeDictationLive.mockResolvedValue(true);
      mocks.finishLiveTyping.mockResolvedValue(ended);
      mocks.stopRecording.mockImplementation(async () => {
        endCapture();
        return {
          status: "ok",
          data: {
            filePath: "/tmp/dictation.wav",
            durationMs: 1_000,
            transcript: "Hello there.",
          },
        };
      });
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await act(async () => {
        mocks.startSystemRecording.mock.lastCall![3].onmessage({
          type: "transcript",
          text: "Hello",
          partial: "the",
        });
      });
      expect(mocks.typeDictationLive).toHaveBeenLastCalledWith(
        expect.any(String),
        "Hello",
        " the",
      );
      await shortcut("released");
      await waitFor(() =>
        expect(useDictationStatus.getState().lastTranscript).toBe(
          "Hello there.",
        ),
      );
      expect(mocks.finishLiveTyping).toHaveBeenLastCalledWith(
        expect.any(String),
        "Hello there.",
      );
      expect(mocks.insertText.mock.calls.flat()).toEqual(inserted);
    },
  );

  it("copies a dictation that found no text field and says so beside the indicator", async () => {
    mocks.runBatch.mockImplementationOnce(hears("Hello."));
    mocks.insertText.mockResolvedValueOnce({ status: "ok", data: "noField" });
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    await shortcut("released");
    await waitFor(() =>
      expect(useDictationStatus.getState().phase).toBe("idle"),
    );
    expect(mocks.copyDictation).toHaveBeenCalledWith("Hello.");
    expect(mocks.hud).toHaveBeenLastCalledWith({
      type: "copied",
      label: expect.any(String),
    });
  });

  // Someone who tapped a shortcut that must be held saw nothing happen.
  it("says to hold the shortcut after a short tap that heard nothing, but only a few times", async () => {
    mocks.settings.dictation_shortcut_modes = ["hold"];
    mocks.settings.dictation_hold_hints_shown = 2;
    mocks.stopRecording.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: { filePath: "/tmp/1.wav", durationMs: 90, speech: "none" },
      };
    });
    try {
      const { rerender } = render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      for (const last of ["hint", "cancelled"]) {
        await shortcut("pressed");
        await shortcut("released");
        await waitFor(() =>
          expect(mocks.hud).toHaveBeenLastCalledWith(
            expect.objectContaining({ type: last }),
          ),
        );
        rerender(<DictationLifecycle />);
      }
    } finally {
      mocks.settings.dictation_shortcut_modes = [];
      delete mocks.settings.dictation_hold_hints_shown;
    }
  });

  it("quiets other audio after the start cue and plays the stop cue once it is back, but never while a meeting records", async () => {
    mocks.settings.dictation_audio_behavior = "mute";
    const view = render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await shortcut("pressed");
    const environment = mocks.startSystemRecording.mock.lastCall?.[4];
    expect(environment.config).toEqual({
      behavior: { type: "mute" },
      preventSleep: true,
      speakersOnly: false,
    });
    expect(environment.delayMs).toBeGreaterThan(0);
    mocks.stopRecording.mockResolvedValueOnce({
      status: "ok",
      data: { filePath: "/tmp/dictation.wav", durationMs: 1_000 },
    });
    await shortcut("released");
    await waitFor(() => expect(mocks.insertText).toHaveBeenCalled());
    expect(mocks.play.mock.calls).toEqual([["librelog", "start", 1]]);
    await act(async () => endCapture());
    await waitFor(() =>
      expect(mocks.play.mock.calls).toEqual([
        ["librelog", "start", 1],
        ["librelog", "stop", 1],
      ]),
    );

    mocks.meeting = { status: "active", loading: false };
    view.rerender(<DictationLifecycle />);
    await shortcut("pressed");
    expect(mocks.startSystemRecording.mock.lastCall?.[4]).toBeNull();
    await shortcut("released");
  });

  /** Presses and lets go of shortcut `source`, then waits for its text. */
  const dictateWith = async (source: number) => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    await act(async () => {
      mocks.listener?.({ payload: { type: "pressed", source } });
    });
    await act(async () => {
      mocks.listener?.({ payload: { type: "released" } });
    });
  };

  it("cleans up what its own shortcut dictates even while cleanup is off", async () => {
    mocks.settings.dictation_cleanup_shortcut = "Control+Alt+KeyC";
    try {
      await dictateWith(1);
      await waitFor(() => expect(mocks.insertText).toHaveBeenCalled());
      expect(mocks.configure).toHaveBeenCalledWith(
        [
          { shortcut: "Control+Alt+Space", mode: "holdOrDoubleTap" },
          { shortcut: "Control+Alt+KeyC", mode: "holdOrDoubleTap" },
        ],
        ["Escape"],
      );
      expect(mocks.prepareDictationRefinement).toHaveBeenCalledWith(
        expect.objectContaining({
          policy: expect.objectContaining({ cleanup: true }),
        }),
      );
    } finally {
      delete mocks.settings.dictation_cleanup_shortcut;
    }
  });

  it("saves what the voice memo shortcut dictates as a new note instead of typing it", async () => {
    mocks.settings.dictation_memo_shortcut = "Control+Alt+KeyM";
    try {
      await dictateWith(1);
      await waitFor(() =>
        expect(mocks.saveVoiceMemo).toHaveBeenCalledWith("Hello"),
      );
      expect(mocks.checkInsertion).not.toHaveBeenCalled();
      expect(mocks.insertText).not.toHaveBeenCalled();
      await waitFor(() =>
        expect(mocks.hud).toHaveBeenLastCalledWith({
          type: "copied",
          label: "Saved as a note",
        }),
      );
    } finally {
      delete mocks.settings.dictation_memo_shortcut;
    }
  });

  it("sends only the dictation finished with Return, not the one after it", async () => {
    render(<DictationLifecycle />);
    await waitFor(() => expect(useDictationStatus.getState().ready).toBe(true));
    for (const [ending, send] of [
      ["releasedToSend", { apps: [], key: "return" }],
      ["released", null],
    ] as const) {
      mocks.insertText.mockClear();
      await shortcut("pressed");
      await shortcut(ending);
      await waitFor(() => expect(mocks.insertText).toHaveBeenCalledOnce());
      expect(mocks.sendAfterInsert).toHaveBeenLastCalledWith(send);
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("idle"),
      );
    }
  });

  it("presses Return after a dictation ending with the send phrase, unless Escape cancels it first", async () => {
    mocks.settings.dictation_send_phrase = true;
    mocks.runBatch.mockImplementation(hears("Hello, send it."));
    let typed!: () => void;
    mocks.insertText.mockImplementation(
      () =>
        new Promise((resolve) => {
          typed = () => resolve({ status: "ok", data: null });
        }),
    );
    try {
      await dictateWith(0);
      await waitFor(() =>
        expect(mocks.sendAfterInsert).toHaveBeenCalledWith({
          apps: [],
          delayMs: 2_000,
        }),
      );
      expect(mocks.insertDictation.mock.lastCall?.[0]).toBe("Hello");
      await waitFor(() =>
        expect(mocks.setActive).toHaveBeenLastCalledWith(true, false),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "cancelled" } });
      });
      expect(mocks.cancelDictationSend).toHaveBeenCalled();
      await act(async () => typed());
      await waitFor(() =>
        expect(mocks.setActive).toHaveBeenLastCalledWith(false, false),
      );
    } finally {
      delete mocks.settings.dictation_send_phrase;
    }
  });

  it("lets a dictation started while Return waits cancel it, and stops it on a release that comes while it is still starting", async () => {
    mocks.settings.dictation_send_phrase = true;
    mocks.runBatch.mockImplementation(hears("Hello, send it."));
    let typed!: () => void;
    mocks.insertText.mockImplementation(
      () =>
        new Promise((resolve) => {
          typed = () => resolve({ status: "ok", data: null });
        }),
    );
    try {
      await dictateWith(0);
      await waitFor(() =>
        expect(mocks.setActive).toHaveBeenLastCalledWith(true, false),
      );
      let insertable!: () => void;
      mocks.checkInsertion.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            insertable = () => resolve({ status: "ok", data: null });
          }),
      );
      mocks.runBatch.mockImplementation(hears("Again"));
      mocks.insertText.mockResolvedValue({ status: "ok", data: null });
      await shortcut("pressed");
      expect(mocks.cancelDictationSend).toHaveBeenCalled();
      await shortcut("released");
      expect(useDictationStatus.getState().phase).toBe("starting");
      await act(async () => insertable());
      await waitFor(() => expect(mocks.stopRecording).toHaveBeenCalledTimes(2));
      await act(async () => typed());
      await waitFor(() =>
        expect(mocks.insertDictation.mock.lastCall?.[0]).toBe("Again"),
      );
    } finally {
      delete mocks.settings.dictation_send_phrase;
    }
  });

  it("sends a hands-free dictation that says the send phrase before its stop phrase, typing neither", async () => {
    Object.assign(mocks.settings, {
      dictation_hands_free: true,
      dictation_stop_phrase: true,
      dictation_stop_phrase_text: "",
      dictation_send_phrase: true,
      ai_language: "en",
    });
    mocks.runBatch.mockImplementation(
      hears("See you at noon, send it, stop dictation."),
    );
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await shortcut("pressed");
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      await act(async () => {
        mocks.startSystemRecording.mock.lastCall?.[3].onmessage({
          type: "stopPhrase",
        });
      });
      await waitFor(() =>
        expect(mocks.insertDictation.mock.lastCall?.[0]).toBe(
          "See you at noon",
        ),
      );
      expect(mocks.sendAfterInsert).toHaveBeenLastCalledWith({
        apps: [],
        delayMs: 2_000,
      });
    } finally {
      for (const key of [
        "dictation_stop_phrase",
        "dictation_stop_phrase_text",
        "dictation_send_phrase",
        "ai_language",
      ])
        delete mocks.settings[key];
      mocks.settings.dictation_hands_free = false;
    }
  });

  it("reads the clipboard for cleanup only when cleanup will use it, and never in an app kept out of context", async () => {
    Object.assign(mocks.settings, {
      dictation_context_clipboard: true,
      dictation_context_exclusions: { apps: ["Slack"], websites: [] },
      dictation_cleanup: false,
    });
    const view = render(<DictationLifecycle />);
    try {
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      const dictate = async () => {
        const done = mocks.recordDictation.mock.calls.length + 1;
        await shortcut("pressed");
        await shortcut("released");
        await waitFor(() =>
          expect(mocks.recordDictation).toHaveBeenCalledTimes(done),
        );
      };
      await dictate();
      expect(mocks.readClipboard).not.toHaveBeenCalled();

      mocks.settings.dictation_cleanup = true;
      view.rerender(<DictationLifecycle />);
      mocks.readDictationMode.mockResolvedValueOnce("excluded");
      await dictate();
      expect(mocks.readDictationMode).toHaveBeenLastCalledWith([
        { id: "excluded", apps: ["Slack"], websites: [] },
      ]);
      expect(mocks.readClipboard).not.toHaveBeenCalled();

      await dictate();
      expect(mocks.readClipboard).toHaveBeenCalledTimes(1);
    } finally {
      for (const key of [
        "dictation_context_clipboard",
        "dictation_context_exclusions",
        "dictation_cleanup",
      ])
        delete mocks.settings[key];
    }
  });

  it("keeps a cancelled dictation's audio in the history when asked to", async () => {
    mocks.settings.dictation_history_keep_cancelled = true;
    mocks.cancelRecordingKeepingAudio.mockImplementation(async () => {
      endCapture();
      return {
        status: "ok",
        data: { filePath: "/tmp/cancelled.wav", durationMs: 8_000 },
      };
    });
    mocks.recordDictation.mockResolvedValue({ audioKept: true });
    try {
      render(<DictationLifecycle />);
      await waitFor(() =>
        expect(useDictationStatus.getState().ready).toBe(true),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "pressed" } });
      });
      await waitFor(() =>
        expect(useDictationStatus.getState().phase).toBe("recording"),
      );
      await act(async () => {
        mocks.listener?.({ payload: { type: "cancelled" } });
      });
      await waitFor(() =>
        expect(mocks.recordDictation).toHaveBeenCalledWith(
          expect.objectContaining({
            cancelled: true,
            audioPath: "/tmp/cancelled.wav",
            rawText: "",
          }),
        ),
      );
      expect(mocks.cancelRecording).not.toHaveBeenCalled();
      expect(mocks.discardRecording).not.toHaveBeenCalled();
    } finally {
      delete mocks.settings.dictation_history_keep_cancelled;
    }
  });

  // Its recording went on without anyone to stop it, and every dictation
  // after it failed as already recording.
  it("lets go of a recording a reloaded window left and keeps what was said, unless its app is unknown", async () => {
    vi.spyOn(dictation, "attachDictation").mockResolvedValueOnce({
      status: "ok",
      data: {
        executor: 0,
        orphans: [
          {
            id: "unknown-app",
            createdAt: "2026-12-23T10:00:00.000Z",
            recording: {
              filePath: "/tmp/one.wav",
              durationMs: 5_000,
              transcript: null,
              silent: false,
            },
            targeted: false,
            app: null,
          },
          {
            id: "recording",
            createdAt: "2026-12-23T10:01:00.000Z",
            recording: null,
            targeted: true,
            app: { name: "Notes", id: null },
          },
        ],
        recordingOwner: "earlier-window",
      },
    });
    mocks.cancelRecordingKeepingAudio.mockResolvedValue({
      status: "ok",
      data: { filePath: "/tmp/two.wav", durationMs: 4_000 },
    });
    mocks.recordDictation.mockResolvedValue({ audioKept: true });
    render(<DictationLifecycle />);
    await waitFor(() => expect(mocks.recordDictation).toHaveBeenCalled());
    expect(mocks.cancelRecordingKeepingAudio).toHaveBeenCalledWith(
      "earlier-window",
    );
    expect(mocks.discardRecording.mock.calls).toEqual([["/tmp/one.wav"]]);
    expect(mocks.recordDictation.mock.calls).toEqual([
      [
        expect.objectContaining({
          id: "recording",
          audioPath: "/tmp/two.wav",
          targetApp: { name: "Notes", id: null },
        }),
      ],
    ]);
  });
});
