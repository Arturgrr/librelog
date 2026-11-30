import { expect, test } from "vitest";

import { llmRunsOnThisComputer } from "./browse";

test("a local server runs on this computer only on a loopback address and not in Ollama's cloud", () => {
  const ollama = (baseUrl: string, modelId = "llama3.2") =>
    llmRunsOnThisComputer({ providerId: "ollama", modelId, baseUrl });

  expect(ollama("http://127.0.0.1:11434/v1")).toBe(true);
  expect(ollama("http://localhost:11434/v1")).toBe(true);
  expect(ollama("http://[::1]:11434/v1")).toBe(true);
  expect(ollama("http://192.168.1.20:11434/v1")).toBe(false);
  expect(ollama("https://ollama.com/v1")).toBe(false);
  expect(ollama("http://127.0.0.1:11434/v1", "gpt-oss:120b-cloud")).toBe(false);
  expect(
    llmRunsOnThisComputer({
      providerId: "lmstudio",
      modelId: "qwen",
      baseUrl: "http://10.0.0.2:1234/v1",
    }),
  ).toBe(false);
  expect(
    llmRunsOnThisComputer({
      providerId: "openai",
      modelId: "gpt-5",
      baseUrl: "http://127.0.0.1:8080/v1",
    }),
  ).toBe(false);
});
