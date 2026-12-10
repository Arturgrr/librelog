import type { UserTemplate, UserTemplateDraft } from "./queries";
import { normalizeTemplateIcon } from "./template-icon";

export const TEMPLATE_FILE_FORMAT = "librelog-summary-template";
const TEMPLATE_FILE_VERSION = 1;
const MAX_TEMPLATE_FILE_BYTES = 256 * 1024;
const MAX_SECTIONS = 50;

export type TemplateFileErrorReason =
  | "tooLarge"
  | "notJson"
  | "notTemplate"
  | "newerVersion";

export class TemplateFileError extends Error {
  constructor(
    readonly reason: TemplateFileErrorReason,
    detail: string = reason,
  ) {
    super(detail);
    this.name = "TemplateFileError";
  }
}

/** A template as a JSON file anyone can import; ids and favorites stay local. */
export function serializeTemplateFile(template: UserTemplate): string {
  return `${JSON.stringify(
    {
      format: TEMPLATE_FILE_FORMAT,
      version: TEMPLATE_FILE_VERSION,
      title: template.title,
      description: template.description,
      ...(template.category ? { category: template.category } : {}),
      ...(template.targets?.length ? { targets: template.targets } : {}),
      icon: template.icon,
      sections: template.sections.map(({ title, description }) => ({
        title,
        description: description ?? "",
      })),
    },
    null,
    2,
  )}\n`;
}

export function templateFileName(title: string): string {
  const name = title
    .trim()
    .replace(/[\\/:*?"<>|\u0000-\u001f]+/gu, " ")
    .replace(/\s+/gu, " ")
    .trim()
    .slice(0, 80);
  return `${name || "Template"}.json`;
}

export function parseTemplateFile(text: string): UserTemplateDraft {
  if (new TextEncoder().encode(text).length > MAX_TEMPLATE_FILE_BYTES) {
    throw new TemplateFileError("tooLarge");
  }
  let value: unknown;
  try {
    value = JSON.parse(text.replace(/^﻿/, ""));
  } catch {
    throw new TemplateFileError("notJson");
  }
  if (!isRecord(value) || value.format !== TEMPLATE_FILE_FORMAT) {
    throw new TemplateFileError("notTemplate");
  }
  if (typeof value.version !== "number" || value.version < 1) {
    throw new TemplateFileError("notTemplate", "version");
  }
  if (value.version > TEMPLATE_FILE_VERSION) {
    throw new TemplateFileError("newerVersion");
  }
  const title = typeof value.title === "string" ? value.title.trim() : "";
  if (!title) throw new TemplateFileError("notTemplate", "title");
  if (value.description !== undefined && typeof value.description !== "string")
    throw new TemplateFileError("notTemplate", "description");
  if (value.category !== undefined && typeof value.category !== "string")
    throw new TemplateFileError("notTemplate", "category");
  if (
    value.targets !== undefined &&
    (!Array.isArray(value.targets) ||
      !value.targets.every((target) => typeof target === "string"))
  )
    throw new TemplateFileError("notTemplate", "targets");
  if (!Array.isArray(value.sections) || value.sections.length > MAX_SECTIONS)
    throw new TemplateFileError("notTemplate", "sections");

  const sections = value.sections.map((section, index) => {
    if (
      !isRecord(section) ||
      typeof section.title !== "string" ||
      !section.title.trim() ||
      (section.description !== undefined &&
        typeof section.description !== "string")
    ) {
      throw new TemplateFileError("notTemplate", `sections[${index}]`);
    }
    return {
      title: section.title.trim(),
      description: (section.description as string | undefined) ?? "",
    };
  });
  const targets = (value.targets as string[] | undefined)
    ?.map((target) => target.trim())
    .filter(Boolean);

  return {
    title,
    description: (value.description as string | undefined) ?? "",
    category: (value.category as string | undefined)?.trim() || undefined,
    targets: targets?.length ? targets : undefined,
    icon: normalizeTemplateIcon(value.icon),
    sections,
  };
}

/** The title, numbered when another template already has it. */
export function uniqueTemplateTitle(title: string, existing: string[]): string {
  const taken = new Set(existing.map((name) => name.trim().toLowerCase()));
  if (!taken.has(title.trim().toLowerCase())) return title;
  for (let number = 2; ; number += 1) {
    const candidate = `${title} (${number})`;
    if (!taken.has(candidate.toLowerCase())) return candidate;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
