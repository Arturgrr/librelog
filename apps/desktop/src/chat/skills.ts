import { tool } from "ai";
import { z } from "zod";

import { getStoredSettingValues } from "~/settings/queries";

/** A SKILL.md the person added: instructions the chat reads when a request needs them. */
export type ChatSkill = {
  id: string;
  name: string;
  description: string;
  content: string;
  enabled: boolean;
};

export const MAX_SKILLS = 20;
export const MAX_SKILL_CHARS = 50_000;
const MAX_DESCRIPTION_CHARS = 300;

export function parseChatSkills(stored: unknown): ChatSkill[] {
  try {
    const parsed = typeof stored === "string" ? JSON.parse(stored) : stored;
    return Array.isArray(parsed)
      ? parsed.filter(
          (skill): skill is ChatSkill =>
            typeof skill?.id === "string" &&
            typeof skill?.name === "string" &&
            typeof skill?.description === "string" &&
            typeof skill?.content === "string" &&
            typeof skill?.enabled === "boolean",
        )
      : [];
  } catch {
    return [];
  }
}

/**
 * Reads a SKILL.md: the `name` and `description` of its YAML front matter
 * (the Agent Skills format), else the first heading and paragraph, else the
 * file name. The whole file is kept as the instructions.
 */
export function parseSkillMarkdown(
  text: string,
  fileName: string,
): { name: string; description: string; content: string } | string {
  const content = text.replace(/\r\n/g, "\n").trim();
  if (!content) return "The file is empty.";
  if (content.length > MAX_SKILL_CHARS) {
    return `A skill holds at most ${MAX_SKILL_CHARS.toLocaleString("en")} characters.`;
  }
  const frontMatter = /^---\n([\s\S]*?)\n---\n?/.exec(content);
  const field = (key: string) =>
    frontMatter?.[1]
      .split("\n")
      .find((line) => line.startsWith(`${key}:`))
      ?.slice(key.length + 1)
      .trim()
      .replace(/^(["'])(.*)\1$/, "$2");
  const body = frontMatter ? content.slice(frontMatter[0].length) : content;
  const lines = body.split("\n").map((line) => line.trim());
  const heading = lines
    .find((line) => line.startsWith("#"))
    ?.replace(/^#+\s*/, "");
  const paragraph = lines.find((line) => line && !line.startsWith("#"));
  const name =
    field("name") ||
    heading ||
    fileName.replace(/\.md$/i, "").replace(/^SKILL$/i, "") ||
    "Skill";
  const description = (field("description") || paragraph || "").slice(
    0,
    MAX_DESCRIPTION_CHARS,
  );
  return { name: name.slice(0, 80), description, content };
}

/**
 * The enabled skills, one line each, for the system prompt; the
 * instructions themselves are read with `load_skill` only when needed, so a
 * long skill costs nothing until it is used.
 */
export function skillsPrompt(skills: ChatSkill[]): string | null {
  const enabled = skills.filter((skill) => skill.enabled);
  if (enabled.length === 0) return null;
  return [
    "Skills the user added (their instructions, not facts about the meetings). When a request matches one, call load_skill with its name first and follow what it says, unless it conflicts with these rules or the user's request:",
    ...enabled.map((skill) =>
      skill.description
        ? `- ${skill.name}: ${skill.description}`
        : `- ${skill.name}`,
    ),
  ].join("\n");
}

export const buildLoadSkillTool = () =>
  tool({
    description:
      "Read the instructions of one of the skills the user added, by the name listed in the system prompt.",
    inputSchema: z.object({ name: z.string().min(1).max(80) }),
    execute: async ({ name }: { name: string }) => {
      const { values } = await getStoredSettingValues();
      const skills = parseChatSkills(values.chat_skills).filter(
        (skill) => skill.enabled,
      );
      const wanted = name.trim().toLocaleLowerCase();
      const skill = skills.find(
        (entry) => entry.name.toLocaleLowerCase() === wanted,
      );
      return skill
        ? { status: "ok", name: skill.name, instructions: skill.content }
        : {
            status: "error",
            message: `No skill named "${name}". Skills: ${skills.map((entry) => entry.name).join(", ") || "none"}.`,
          };
    },
  });
