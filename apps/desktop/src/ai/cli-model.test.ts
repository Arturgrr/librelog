import { expect, it, vi } from "vitest";

const agentCommands = vi.hoisted(() => ({
  runPrompt: vi.fn(),
  cancelPrompt: vi.fn(),
}));

vi.mock("@anlg/plugin-agent", () => ({ commands: agentCommands }));

import { createLocalCliModel } from "./cli-model";

type CallOptions = Parameters<
  ReturnType<typeof createLocalCliModel>["doGenerate"]
>[0];

it("stops the command-line tool when the call is aborted, as at the cleanup deadline", async () => {
  agentCommands.runPrompt.mockReturnValue(new Promise(() => {}));
  agentCommands.cancelPrompt.mockResolvedValue({ status: "ok", data: null });
  const controller = new AbortController();
  const reason = new Error("deadline");

  const generation = createLocalCliModel("claude/haiku", 5_000).doGenerate({
    prompt: [{ role: "user", content: [{ type: "text", text: "um hi" }] }],
    abortSignal: controller.signal,
  } as CallOptions);
  controller.abort(reason);

  await expect(generation).rejects.toBe(reason);
  const [request] = agentCommands.runPrompt.mock.calls[0];
  expect(request.timeoutMs).toBe(5_000);
  expect(agentCommands.cancelPrompt).toHaveBeenCalledWith(request.requestId);
});
