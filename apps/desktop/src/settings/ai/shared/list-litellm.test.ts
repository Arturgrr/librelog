import { beforeEach, expect, it, vi } from "vitest";

import {
  listLiteLlmModels,
  listLiteLlmTranscriptionModels,
} from "./list-litellm";

import { providerFetch } from "~/ai/provider-fetch";

vi.mock("~/ai/provider-fetch", () => ({ providerFetch: vi.fn() }));

const BASE = "http://localhost:4000/v1";

beforeEach(() => vi.resetAllMocks());

it("splits a proxy's text and transcription models by mode, without a key", async () => {
  vi.mocked(providerFetch).mockImplementation(async () =>
    Response.json({
      data: [
        {
          model_name: "team-writer",
          model_info: { mode: "chat", supports_vision: true },
        },
        { model_name: "team-writer", model_info: { mode: "chat" } },
        { model_name: "ears", model_info: { mode: "audio_transcription" } },
        { model_name: "vectors", model_info: { mode: "embedding" } },
        { model_name: "unlabelled", model_info: { mode: null } },
      ],
    }),
  );

  const text = await listLiteLlmModels(BASE, "");
  expect([...text.models].sort()).toEqual(["team-writer", "unlabelled"]);
  expect(text.ignored.map(({ id }) => id)).toEqual(["ears", "vectors"]);
  expect(text.metadata["team-writer"]).toEqual({
    input_modalities: ["text", "image"],
  });
  expect(await listLiteLlmTranscriptionModels(BASE, "")).toEqual(["ears"]);
  expect(providerFetch).toHaveBeenCalledWith(`${BASE}/model/info`, {
    method: "GET",
    headers: {},
  });
});

it("tells models apart by name when the key can't read model info", async () => {
  vi.mocked(providerFetch).mockImplementation(async (url) =>
    String(url).endsWith("/model/info")
      ? new Response("no", { status: 403 })
      : Response.json({
          data: [
            { id: "gpt-5.6" },
            { id: "whisper-1" },
            { id: "gpt-transcribe" },
          ],
        }),
  );

  expect((await listLiteLlmModels(BASE, "key")).models).toEqual(["gpt-5.6"]);
  expect(await listLiteLlmTranscriptionModels(BASE, "key")).toEqual([
    "whisper-1",
    "gpt-transcribe",
  ]);
});
