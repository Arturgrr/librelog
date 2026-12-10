import type { LanguageModel } from "ai";
import { beforeEach, expect, it, vi } from "vitest";

import type { TaskArgsMapTransformed } from ".";
import { enhanceWorkflow } from "./enhance-workflow";

import { formatAboutMe } from "~/ai/about-me";
import { formatSummaryDetailGuidance } from "~/services/enhancer/summary-length";

const mocks = vi.hoisted(() => ({ render: vi.fn(), streamText: vi.fn() }));
vi.mock("@anlg/plugin-template", () => ({
  commands: { render: mocks.render },
}));
vi.mock("ai", async (importOriginal) => ({
  ...(await importOriginal<typeof import("ai")>()),
  streamText: mocks.streamText,
}));

beforeEach(() => {
  vi.clearAllMocks();
  mocks.render.mockImplementation(async (input) => ({
    status: "ok",
    data: input.enhanceSystem ? "Rendered system prompt" : "Meeting transcript",
  }));
  mocks.streamText.mockImplementation(() => ({
    fullStream: (async function* () {
      yield {
        type: "text-delta",
        id: "1",
        text: "The team agreed to ship Friday.",
      };
    })(),
  }));
});

it("passes custom formatting to the renderer without adding layout rules", async () => {
  const formatOverride =
    "Write an executive overview in prose, followed by discussion prose and bullets.";
  const args: TaskArgsMapTransformed["enhance"] = {
    language: "en",
    formatOverride,
    session: { title: "Launch", startedAt: null, endedAt: null, event: null },
    participants: [],
    template: null,
    preMeetingMemo: "",
    postMeetingMemo: "",
    transcripts: [
      {
        startedAt: null,
        endedAt: null,
        nowMs: null,
        segments: [{ speaker: "John", text: "a".repeat(636), startMs: null }],
      },
    ],
    imageContext: [],
    lengthPolicy: {
      transcript_characters: 636,
      guidance: {
        max_characters: 636,
        min_sections: 1,
        max_sections: 2,
      },
    },
    dictionaryTerms: [],
    aboutMe: "",
    instruction: "",
    transcriptSignature: "",
  };
  const chunks = [];
  for await (const chunk of enhanceWorkflow.executeWorkflow!({
    model: { provider: "openai.responses" } as LanguageModel,
    args,
    onProgress: vi.fn(),
    signal: new AbortController().signal,
  }))
    chunks.push(chunk);
  expect(chunks).toHaveLength(1);
  expect(mocks.streamText).toHaveBeenCalledTimes(1);
  const request = mocks.streamText.mock.calls[0][0];
  expect(mocks.render).toHaveBeenCalledWith({
    enhanceSystem: { language: "en", formatOverride },
  });
  expect(request.system).toContain("Rendered system prompt");
  expect(request.system).toContain(formatSummaryDetailGuidance(false));
  expect(request.system).not.toMatch(
    /never put prose|bullets per section|# Next Steps/,
  );
  expect(request.prompt).toContain("Keep the requested structure");
  expect(request.prompt).not.toMatch(/\d to \d sections/);
  expect(request.maxOutputTokens).toBeUndefined();
});

it("adds length guidance to prompts rendered from a template with sections", async () => {
  const args: TaskArgsMapTransformed["enhance"] = {
    language: "en",
    formatOverride: "",
    session: { title: "Launch", startedAt: null, endedAt: null, event: null },
    participants: [],
    template: {
      title: "1:1 Meeting",
      description: null,
      sections: [
        { title: "Updates", description: "" },
        { title: "Next Steps", description: "" },
      ],
    },
    preMeetingMemo: "",
    postMeetingMemo: "",
    transcripts: [
      {
        startedAt: null,
        endedAt: null,
        nowMs: null,
        segments: [
          { speaker: "John", text: "a".repeat(10_000), startMs: null },
        ],
      },
    ],
    imageContext: [],
    lengthPolicy: {
      transcript_characters: 10_000,
      guidance: {
        max_characters: 10_000,
        min_sections: 3,
        max_sections: 6,
      },
    },
    dictionaryTerms: [],
    aboutMe: "",
    instruction: "",
    transcriptSignature: "",
  };
  for await (const _ of enhanceWorkflow.executeWorkflow!({
    model: { provider: "anthropic.messages" } as LanguageModel,
    args,
    onProgress: vi.fn(),
    signal: new AbortController().signal,
  })) {
    // drain the stream
  }
  const request = mocks.streamText.mock.calls[0][0];
  expect(request.prompt).toContain("Summary length:");
  expect(request.prompt).toContain("Keep every requested template section");
  expect(request.prompt).not.toMatch(/\d to \d sections/);
  expect(request.maxOutputTokens).toBe(64_000);
});

it("sends the regenerate instruction and the user's About me to the model", async () => {
  const args: TaskArgsMapTransformed["enhance"] = {
    language: "en",
    formatOverride: "",
    session: { title: "Launch", startedAt: null, endedAt: null, event: null },
    participants: [],
    template: {
      title: "1:1 Meeting",
      description: null,
      sections: [{ title: "Updates", description: "" }],
    },
    preMeetingMemo: "",
    postMeetingMemo: "",
    transcripts: [
      {
        startedAt: null,
        endedAt: null,
        nowMs: null,
        segments: [{ speaker: "John", text: "a".repeat(636), startMs: null }],
      },
    ],
    imageContext: [],
    lengthPolicy: null,
    dictionaryTerms: [],
    aboutMe: formatAboutMe({ role: "Head of Sales", aboutMe: "" }),
    instruction: "Write it in Spanish",
    transcriptSignature: "",
  };
  mocks.streamText.mockImplementation(() => ({
    fullStream: (async function* () {
      yield { type: "text-delta", id: "1", text: "# Novedades\n\n- Listo" };
    })(),
  }));
  for await (const _ of enhanceWorkflow.executeWorkflow!({
    model: { provider: "openai.responses" } as LanguageModel,
    args,
    onProgress: vi.fn(),
    signal: new AbortController().signal,
  })) {
    // drain the stream
  }

  const request = mocks.streamText.mock.calls[0][0];
  expect(request.prompt).toContain("Write it in Spanish");
  expect(request.system).toContain("Head of Sales");
  // A translated section heading is not retried as a template mismatch.
  expect(mocks.streamText).toHaveBeenCalledTimes(1);
});

it("summarizes a meeting too long for the model's context in parts and merges them", async () => {
  mocks.render.mockImplementation(async (input) => {
    if (input.enhanceSystem) return { status: "ok", data: "System" };
    const user = input.enhanceUser;
    const lines = user.transcripts.flatMap(
      (transcript: { segments: Array<{ id: string; text: string }> }) =>
        transcript.segments.map((segment) => `[${segment.id}] ${segment.text}`),
    );
    return {
      status: "ok",
      data: [
        user.part ? `PART ${user.part.index}/${user.part.total}` : "",
        ...lines,
        ...(user.partialSummaries ?? []).map((text: string) => `> ${text}`),
      ].join("\n"),
    };
  });
  let call = 0;
  mocks.streamText.mockImplementation(() => {
    call += 1;
    const text = `# Notes ${call} [s${call}]`;
    return {
      fullStream: (async function* () {
        yield { type: "text-delta", id: "1", text };
      })(),
    };
  });
  const args: TaskArgsMapTransformed["enhance"] = {
    language: "en",
    formatOverride: "",
    session: { title: "Offsite", startedAt: null, endedAt: null, event: null },
    participants: [],
    template: null,
    preMeetingMemo: "",
    postMeetingMemo: "",
    transcripts: [
      {
        startedAt: null,
        endedAt: null,
        nowMs: null,
        segments: Array.from({ length: 12 }, (_, index) => ({
          id: `s${index + 1}`,
          speaker: "Ana",
          text: "word ".repeat(400),
          startMs: null,
        })),
      },
    ],
    imageContext: [],
    lengthPolicy: null,
    dictionaryTerms: [],
    aboutMe: "",
    instruction: "",
    transcriptSignature: "",
    llm: { provider: "ollama", model: "small" },
    modelParameters: { temperature: 0.2 },
  };
  const onProgress = vi.fn();
  const texts: string[] = [];
  for await (const chunk of enhanceWorkflow.executeWorkflow!({
    model: { provider: "ollama.chat" } as LanguageModel,
    args,
    onProgress,
    signal: new AbortController().signal,
  })) {
    if (chunk.type === "text-delta") texts.push(chunk.text);
  }

  const requests = mocks.streamText.mock.calls.map(([request]) => request);
  const partCount = requests.length - 1;
  expect(partCount).toBeGreaterThan(1);
  expect(requests[0].prompt).toContain(`PART 1/${partCount}`);
  expect(requests[0].prompt).toContain("[s1]");
  expect(requests[0].prompt).not.toContain("[s12]");
  expect(onProgress).toHaveBeenCalledWith({
    type: "summarizing-part",
    part: partCount,
    total: partCount,
  });
  const merge = requests[partCount].prompt;
  expect(merge).not.toContain("word word");
  expect(merge).toContain("> # Notes 1 [s1]");
  expect(merge).toContain(`> # Notes ${partCount} [s${partCount}]`);
  expect(requests.every((request) => request.temperature === 0.2)).toBe(true);
  // Only the merged summary reaches the note.
  expect(texts.join("")).toBe(`# Notes ${partCount + 1} [s${partCount + 1}]`);
});
