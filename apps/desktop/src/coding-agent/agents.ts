import type { CodingAgent } from "@anlg/plugin-agent";

export const CODING_AGENT_NAMES: Record<CodingAgent, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  opencode: "OpenCode",
};

export function isCodingAgent(value: string): value is CodingAgent {
  return value in CODING_AGENT_NAMES;
}
