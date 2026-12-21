import { describe, expect, it, vi } from "vitest";

const queries = vi.hoisted(() => ({ getStoredSettingValues: vi.fn() }));
vi.mock("~/settings/queries", () => queries);

import {
  buildLoadSkillTool,
  type ChatSkill,
  parseSkillMarkdown,
  skillsPrompt,
} from "./skills";

const skill = (name: string, enabled = true): ChatSkill => ({
  id: name,
  name,
  description: `Does ${name}`,
  content: `# ${name}\nSteps`,
  enabled,
});

describe("chat skills", () => {
  it("reads the name and description from the front matter or the text", () => {
    expect(
      parseSkillMarkdown(
        '---\nname: weekly-recap\ndescription: "Write the weekly recap"\n---\n# Recap\nSteps',
        "SKILL.md",
      ),
    ).toMatchObject({
      name: "weekly-recap",
      description: "Write the weekly recap",
    });
    expect(
      parseSkillMarkdown("# Follow-up email\nDraft the email.", "SKILL.md"),
    ).toMatchObject({
      name: "Follow-up email",
      description: "Draft the email.",
    });
    expect(parseSkillMarkdown("Just text", "triage.md")).toMatchObject({
      name: "triage",
    });
    expect(typeof parseSkillMarkdown("  ", "SKILL.md")).toBe("string");
  });

  it("lists only enabled skills in the prompt", () => {
    expect(skillsPrompt([skill("off", false)])).toBeNull();
    const prompt = skillsPrompt([skill("recap"), skill("off", false)]);
    expect(prompt).toContain("- recap: Does recap");
    expect(prompt).not.toContain("off");
  });

  it("loads an enabled skill's instructions by name", async () => {
    queries.getStoredSettingValues.mockResolvedValue({
      values: {
        chat_skills: JSON.stringify([skill("Recap"), skill("off", false)]),
      },
    });
    const load = (name: string) =>
      buildLoadSkillTool().execute!(
        { name },
        {} as never,
      ) as unknown as Promise<Record<string, unknown>>;
    expect(await load("recap")).toMatchObject({
      status: "ok",
      instructions: "# Recap\nSteps",
    });
    expect(await load("off")).toMatchObject({ status: "error" });
  });
});
