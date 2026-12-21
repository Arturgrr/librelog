import { describe, expect, test, vi } from "vitest";

import { prewarmLanguageModel } from "./useLLMConnection";

describe("prewarming the cleanup model", () => {
  test("starts the built-in server for its model", async () => {
    const ensureServer = vi.fn(async () => ({}));
    const fetch = vi.fn();
    await prewarmLanguageModel(
      { providerId: "builtin", modelId: "qwen3-1.7b", baseUrl: "" },
      { ensureServer, fetch },
    );
    expect(ensureServer).toHaveBeenCalledWith("qwen3-1.7b");
    expect(fetch).not.toHaveBeenCalled();
  });

  test("loads an Ollama model with an empty prompt, and leaves others alone", async () => {
    const ensureServer = vi.fn();
    const fetch = vi.fn(async () => new Response("{}"));
    await prewarmLanguageModel(
      {
        providerId: "ollama",
        modelId: "llama3.2",
        baseUrl: "http://127.0.0.1:11434/v1",
      },
      { ensureServer, fetch },
    );
    expect(fetch).toHaveBeenCalledWith(
      "http://127.0.0.1:11434/api/generate",
      expect.objectContaining({
        body: JSON.stringify({ model: "llama3.2", keep_alive: "10m" }),
      }),
    );
    await prewarmLanguageModel(
      { providerId: "openai", modelId: "gpt", baseUrl: "https://x" },
      { ensureServer, fetch },
    );
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(ensureServer).not.toHaveBeenCalled();
  });
});
