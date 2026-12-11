import { describe, expect, it } from "vitest";

import { chooseCleanupPrompt, parseCleanupPrompts } from "./cleanup-prompts";
import { codeCommandsOn } from "./code-commands";

const prompts = parseCleanupPrompts(
  JSON.stringify([
    { id: "email", name: "Email", prompt: "Write an email.", shortcut: "" },
    { id: "agent", name: "Agent", prompt: "Write a prompt.", shortcut: "" },
    { id: "empty", name: "Empty", prompt: "  ", shortcut: "" },
  ]),
);

describe("chooseCleanupPrompt", () => {
  it("uses the mode's prompt, or none where the mode chose none, and else the active one", () => {
    const choose = (promptId: string | null, active = "email") =>
      chooseCleanupPrompt({ prompts, active, mode: { promptId } })?.id ?? null;

    expect(choose(null)).toBe("email");
    expect(choose("agent")).toBe("agent");
    expect(choose("none")).toBeNull();
    expect(choose("deleted")).toBe("email");
    expect(choose(null, "empty")).toBeNull();
    expect(choose(null, "")).toBeNull();
  });
});

describe("codeCommandsOn", () => {
  it("follows the mode, and else the setting in code editors and terminals only", () => {
    const vscode = { name: "Code", id: "com.microsoft.VSCode" };
    const ghostty = { name: "Ghostty", id: null };
    const mail = { name: "Mail", id: "com.apple.mail" };
    const on = (
      enabled: boolean,
      codeCommands: boolean | null,
      app: { name: string; id: string | null },
    ) => codeCommandsOn({ enabled, mode: { codeCommands }, app });

    expect(on(true, null, vscode)).toBe(true);
    expect(on(true, null, ghostty)).toBe(true);
    expect(on(true, null, mail)).toBe(false);
    expect(on(false, null, vscode)).toBe(false);
    expect(on(false, true, mail)).toBe(true);
    expect(on(true, false, vscode)).toBe(false);
  });
});
