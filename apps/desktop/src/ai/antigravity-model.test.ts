import { expect, it, vi } from "vitest";

const agentCommands = vi.hoisted(() => ({
  runPrompt: vi.fn(),
  cancelPrompt: vi.fn(),
}));

vi.mock("@anlg/plugin-agent", () => ({ commands: agentCommands }));

import { createAntigravityModel } from "./antigravity-model";

type CallOptions = Parameters<
  ReturnType<typeof createAntigravityModel>["doGenerate"]
>[0];

const OPTIONS = {
  prompt: [
    { role: "system", content: "Be brief." },
    { role: "user", content: [{ type: "text", text: "What did we decide?" }] },
  ],
  tools: [
    {
      type: "function",
      name: "search_meetings",
      description: "Search",
      inputSchema: { type: "object" },
    },
  ],
} as CallOptions;

it("lets the chat call the app's tools with a JSON reply, and only those", async () => {
  const model = createAntigravityModel("gemini-3.1-pro-high");
  const reply = (name: string) =>
    `\`\`\`json\n{"tool_calls":[{"name":"${name}","input":{"query":"budget"}}]}\n\`\`\``;

  agentCommands.runPrompt.mockResolvedValue({
    status: "ok",
    data: reply("search_meetings"),
  });
  const called = await model.doGenerate(OPTIONS);
  expect(called.finishReason.unified).toBe("tool-calls");
  expect(called.content).toEqual([
    {
      type: "tool-call",
      toolCallId: expect.any(String),
      toolName: "search_meetings",
      input: '{"query":"budget"}',
    },
  ]);
  const [request] = agentCommands.runPrompt.mock.calls[0];
  expect(request).toMatchObject({
    provider: "antigravity",
    model: "gemini-3.1-pro-high",
    prompt: "What did we decide?",
  });
  expect(request.system).toContain("search_meetings");

  agentCommands.runPrompt.mockResolvedValue({
    status: "ok",
    data: reply("delete_everything"),
  });
  const text = await model.doGenerate(OPTIONS);
  expect(text.content[0].type).toBe("text");
});
