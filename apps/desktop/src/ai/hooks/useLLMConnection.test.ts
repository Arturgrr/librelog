import { fetch as tauriFetch } from "@tauri-apps/plugin-http";
import { renderHook } from "@testing-library/react";
import { generateText, streamText } from "ai";
import { afterEach, expect, it, vi } from "vitest";

import { useDictationCleanupModel, useLanguageModel } from "./useLLMConnection";

const mocks = vi.hoisted(() => ({
  provider: "custom" as string,
  cleanupProvider: "",
  cleanupModel: "",
}));
const managed = vi.hoisted(() => ({ ready: true, disabled: false }));
// What it hides has its own test.
vi.mock("~/ai/private-data", () => ({
  withPrivateDataHidden: (model: unknown) => model,
}));
vi.mock("@tauri-apps/plugin-http", () => ({ fetch: vi.fn() }));
vi.mock("~/settings/servers/api", () => ({
  useConnections: () => ({ data: [], isPending: false }),
}));
vi.mock("~/spaces/models", () => ({
  blockedServer: () => null,
  useBlockedServer: () => ({ checked: true, server: null }),
  useNoteModels: () => ({ status: "own", team: null }),
}));
vi.mock("~/settings/queries", () => ({
  useSettingsReady: () => managed.ready,
}));
vi.mock("~/settings/providers", () => ({
  useAiProvider: () => ({
    type: "llm",
    base_url: "http://127.0.0.1:8000/v1",
    api_key: "local-key",
  }),
}));
vi.mock("~/shared/config", () => ({
  useConfigValues: () => ({
    intelligence_disabled: managed.disabled,
    current_llm_provider: mocks.provider,
    current_llm_model: "mtplx",
    current_llm_reasoning_effort: "default",
    dictation_cleanup_provider: mocks.cleanupProvider,
    dictation_cleanup_model: mocks.cleanupModel,
  }),
}));

afterEach(() => {
  mocks.provider = "custom";
  mocks.cleanupProvider = "";
  mocks.cleanupModel = "";
});

it.each([false, true])(
  "generates through Custom with an origin-restricted local server (stream: %s)",
  async (stream) => {
    vi.mocked(tauriFetch).mockImplementation(async (input, init) => {
      const headers = new Headers(init?.headers);
      if (headers.get("Origin") !== "")
        return new Response(null, { status: 403 });
      if (headers.get("Authorization") !== "Bearer local-key")
        return new Response(null, { status: 401 });
      expect(String(input)).toBe("http://127.0.0.1:8000/v1/chat/completions");
      const body = JSON.parse(String(init?.body));
      expect(body.model).toBe("mtplx");
      if (body.stream) {
        const chunk = {
          id: "local-completion",
          model: "mtplx",
          created: 0,
          choices: [
            {
              index: 0,
              delta: { content: "Local summary" },
              finish_reason: "stop",
            },
          ],
        };
        return new Response(
          `data: ${JSON.stringify(chunk)}\n\ndata: [DONE]\n\n`,
          { headers: { "Content-Type": "text/event-stream" } },
        );
      }
      return Response.json({
        id: "local-completion",
        model: "mtplx",
        created: 0,
        choices: [
          {
            index: 0,
            message: { role: "assistant", content: "Local summary" },
            finish_reason: "stop",
          },
        ],
      });
    });

    const { result, unmount } = renderHook(() => useLanguageModel());
    expect(result.current).not.toBeNull();
    const options = {
      model: result.current!,
      prompt: "Summarize the meeting",
      maxRetries: 0,
    };
    const completion = stream
      ? streamText(options)
      : await generateText(options);
    expect(await completion.text).toBe("Local summary");
    unmount();
  },
);

it("cleans up dictation with the model chosen for it, or the selected one when none is", async () => {
  const asked: string[] = [];
  vi.mocked(tauriFetch).mockImplementation(async (_input, init) => {
    const body = JSON.parse(String(init?.body));
    asked.push(body.model);
    return Response.json({
      id: "cleanup",
      model: body.model,
      created: 0,
      choices: [
        {
          index: 0,
          message: { role: "assistant", content: "Cleaned." },
          finish_reason: "stop",
        },
      ],
    });
  });
  const cleanUp = async () => {
    const { result, unmount } = renderHook(() => useDictationCleanupModel());
    await generateText({
      model: result.current!,
      prompt: "um hello",
      maxRetries: 0,
    });
    unmount();
  };

  await cleanUp();
  mocks.cleanupProvider = "custom";
  mocks.cleanupModel = "fast-cleanup";
  await cleanUp();
  expect(asked).toEqual(["mtplx", "fast-cleanup"]);
});

it("sends OpenRouter app-attribution headers for the BYOK openrouter provider", async () => {
  mocks.provider = "openrouter";
  vi.mocked(tauriFetch).mockImplementation(async (input, init) => {
    const headers = new Headers(
      init?.headers ?? (input instanceof Request ? input.headers : undefined),
    );
    expect(headers.get("HTTP-Referer")).toBe(
      "https://github.com/Arturgrr/librelog",
    );
    expect(headers.get("X-OpenRouter-Title")).toBe("Librelog");
    expect(headers.get("X-OpenRouter-Categories")).toBe(
      "writing-assistant,personal-agent",
    );
    return Response.json({
      id: "openrouter-completion",
      model: "mtplx",
      created: 0,
      choices: [
        {
          index: 0,
          message: { role: "assistant", content: "Hello from OpenRouter" },
          finish_reason: "stop",
        },
      ],
    });
  });

  const { result, unmount } = renderHook(() => useLanguageModel());
  expect(result.current).not.toBeNull();
  const completion = await generateText({
    model: result.current!,
    prompt: "Summarize the meeting",
    maxRetries: 0,
  });
  expect(await completion.text).toBe("Hello from OpenRouter");
  unmount();
});

it.each([
  { ready: true, disabled: true },
  { ready: false, disabled: false },
])(
  "constructs no model before settings load or while intelligence is managed off (%j)",
  (state) => {
    managed.ready = state.ready;
    managed.disabled = state.disabled;
    vi.mocked(tauriFetch).mockClear();
    try {
      const { result, unmount } = renderHook(() => useLanguageModel());
      expect(result.current).toBeNull();
      expect(tauriFetch).not.toHaveBeenCalled();
      unmount();
    } finally {
      managed.ready = true;
      managed.disabled = false;
    }
  },
);
