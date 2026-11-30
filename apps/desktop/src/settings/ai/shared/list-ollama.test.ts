import { expect, test, vi } from "vitest";

const pullResponses: string[][] = [];

vi.mock("@tauri-apps/plugin-http", () => ({
  fetch: async () =>
    new Response(
      new ReadableStream({
        start(controller) {
          for (const line of pullResponses.shift() ?? []) {
            controller.enqueue(new TextEncoder().encode(`${line}\n`));
          }
          controller.close();
        },
      }),
      { status: 200, headers: { "Content-Type": "application/x-ndjson" } },
    ),
}));

import { pullOllamaModel } from "./list-ollama";

test("an Ollama pull reports the progress of all its layers together", async () => {
  pullResponses.push([
    JSON.stringify({ status: "pulling manifest" }),
    JSON.stringify({
      status: "pulling a",
      digest: "a",
      total: 300,
      completed: 150,
    }),
    JSON.stringify({
      status: "pulling b",
      digest: "b",
      total: 100,
      completed: 50,
    }),
    JSON.stringify({
      status: "pulling a",
      digest: "a",
      total: 300,
      completed: 300,
    }),
    JSON.stringify({
      status: "pulling b",
      digest: "b",
      total: 100,
      completed: 100,
    }),
    JSON.stringify({ status: "success" }),
  ]);
  const progress: Array<number | null> = [];

  await pullOllamaModel("http://localhost:11434/v1", "llama3.2", (update) =>
    progress.push(update.fraction),
  );

  expect(progress).toEqual([null, 0.5, 0.5, 0.875, 1, 1]);
});

test("an Ollama pull that fails rejects with Ollama's message", async () => {
  pullResponses.push([
    JSON.stringify({ status: "pulling manifest" }),
    JSON.stringify({ error: "pull model manifest: file does not exist" }),
  ]);

  await expect(
    pullOllamaModel("http://localhost:11434/v1", "no-such-model", () => {}),
  ).rejects.toThrow("pull model manifest: file does not exist");
});
