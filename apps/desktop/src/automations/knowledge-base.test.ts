import { MockLanguageModelV3 } from "ai/test";
import { beforeEach, describe, expect, test, vi } from "vitest";

const { execute, setSettingValues, loadSnapshot } = vi.hoisted(() => ({
  execute: vi.fn(),
  setSettingValues: vi.fn(),
  loadSnapshot: vi.fn(),
}));
vi.mock("~/db", () => ({ liveQueryClient: { execute } }));
vi.mock("~/settings/queries", () => ({ setSettingValues }));
vi.mock("~/session/content-queries", () => ({
  loadSessionContentSnapshot: loadSnapshot,
}));

import {
  type KnowledgeTopic,
  mergeKnowledge,
  searchKnowledge,
  updateKnowledgeBase,
} from "./knowledge-base";

const now = new Date("2026-12-21T10:00:00Z");
const fact = (text: string, sessionId = "m1") => ({
  text,
  sessionId,
  meetingTitle: "Sync",
  date: "2026-12-20T10:00:00Z",
});

const existing: KnowledgeTopic[] = [
  {
    title: "Acme launch",
    facts: [fact("Acme's launch is on April 30.")],
    updatedAt: "2026-12-01T00:00:00Z",
  },
];

describe("the knowledge base", () => {
  beforeEach(() => vi.clearAllMocks());

  test("adds facts to the topic of the same name, newest first, without repeats", () => {
    const merged = mergeKnowledge(
      existing,
      [
        {
          topic: "acme LAUNCH",
          ...fact("Acme's launch moved to May 12.", "m2"),
        },
        { topic: "Acme launch", ...fact("acme's launch is on  April 30.") },
        { topic: "Hiring", ...fact("Two designers start in January.", "m2") },
        { topic: "  ", ...fact("Lost.") },
      ],
      now,
    );
    expect(merged.map((topic) => topic.title).sort()).toEqual([
      "Acme launch",
      "Hiring",
    ]);
    const acme = merged.find((topic) => topic.title === "Acme launch")!;
    expect(acme.facts.map((entry) => entry.text)).toEqual([
      "Acme's launch moved to May 12.",
      "Acme's launch is on April 30.",
    ]);
    expect(acme.updatedAt).toBe(now.toISOString());
  });

  test("finds topics by their title or facts", () => {
    const topics = mergeKnowledge(
      existing,
      [{ topic: "Hiring", ...fact("Two designers start in January.") }],
      now,
    );
    expect(searchKnowledge(topics, "designers", 5).map((t) => t.title)).toEqual(
      ["Hiring"],
    );
    expect(searchKnowledge(topics, "acme", 5)[0].facts).toHaveLength(1);
    expect(searchKnowledge(topics, "", 1)).toHaveLength(1);
    expect(searchKnowledge(topics, "nothing here", 5)).toEqual([]);
  });

  test("reads the meetings since the last update and keeps each fact's meeting", async () => {
    execute.mockResolvedValue([{ id: "m9" }]);
    loadSnapshot.mockResolvedValue({
      sessionId: "m9",
      title: "Acme weekly",
      createdAt: "2026-12-20T15:00:00Z",
      participants: [],
      enhancedNotes: [],
      rawMarkdown: "Launch moved to May 12.",
      transcripts: [],
    });
    const model = new MockLanguageModelV3({
      doGenerate: async () => ({
        content: [
          {
            type: "text" as const,
            text: JSON.stringify({
              facts: [
                {
                  topic: "Acme launch",
                  fact: "Launch moved to May 12.",
                  meeting: 1,
                  quote: "Launch moved to May 12",
                },
                {
                  topic: "Acme launch",
                  fact: "The launch party has 80 guests.",
                  meeting: 1,
                  quote: "80 guests are coming to the party",
                },
                {
                  topic: "Ghost",
                  fact: "From no meeting.",
                  meeting: 7,
                  quote: "",
                },
              ],
            }),
          },
        ],
        finishReason: { unified: "stop" as const, raw: "stop" },
        usage: {
          inputTokens: { total: 4, noCache: 4, cacheRead: 0, cacheWrite: 0 },
          outputTokens: { total: 2, text: 2, reasoning: 0 },
        },
        warnings: [],
      }),
    });

    const read = await updateKnowledgeBase({
      model,
      topics: existing,
      updatedAt: "2026-12-19T00:00:00Z",
      now,
    });

    expect(read).toBe(1);
    expect(execute.mock.calls[0][1]).toEqual(["2026-12-19T00:00:00.000Z"]);
    const saved = setSettingValues.mock.calls[0][0];
    expect(saved.knowledge_base_updated_at).toBe(now.toISOString());
    const topics = JSON.parse(saved.knowledge_base_topics) as KnowledgeTopic[];
    expect(topics.map((topic) => topic.title)).toEqual(["Acme launch"]);
    expect(topics[0].facts.slice(0, 2)).toMatchObject([
      { text: "The launch party has 80 guests.", check: "not_found" },
      {
        text: "Launch moved to May 12.",
        sessionId: "m9",
        meetingTitle: "Acme weekly",
        check: "found",
      },
    ]);
  });
});
