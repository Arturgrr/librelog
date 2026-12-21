export type ScratchpadTab = { id: string; title: string; text: string };

export const MAX_SCRATCHPAD_TABS = 12;
const MAX_TITLE_CHARS = 40;

/** The stored tabs; never empty, so the scratchpad always has one to type in. */
export function parseScratchpadTabs(
  value: string | undefined,
  newId: () => string = () => crypto.randomUUID(),
): ScratchpadTab[] {
  let parsed: unknown = null;
  try {
    parsed = value ? JSON.parse(value) : null;
  } catch {
    parsed = null;
  }
  const tabs = Array.isArray(parsed)
    ? parsed
        .flatMap((entry): ScratchpadTab[] => {
          if (!entry || typeof entry !== "object") return [];
          const tab = entry as Record<string, unknown>;
          if (typeof tab.id !== "string" || !tab.id) return [];
          return [
            {
              id: tab.id,
              title: typeof tab.title === "string" ? tab.title : "",
              text: typeof tab.text === "string" ? tab.text : "",
            },
          ];
        })
        .slice(0, MAX_SCRATCHPAD_TABS)
    : [];
  return tabs.length > 0 ? tabs : [{ id: newId(), title: "", text: "" }];
}

/** A tab's name: its own title, else its first line, else null for "Untitled". */
export function scratchpadTabLabel(tab: ScratchpadTab): string | null {
  const label =
    tab.title.trim() ||
    tab.text
      .split("\n")
      .map((line) => line.trim())
      .find(Boolean) ||
    "";
  if (!label) return null;
  return label.length > MAX_TITLE_CHARS
    ? `${label.slice(0, MAX_TITLE_CHARS - 1)}…`
    : label;
}

/**
 * The tabs left after closing `id`, and the one to show next: its neighbor,
 * or a fresh tab when it was the last one.
 */
export function closeScratchpadTab(
  tabs: ScratchpadTab[],
  id: string,
  newId: () => string = () => crypto.randomUUID(),
): { tabs: ScratchpadTab[]; activeId: string } {
  const index = tabs.findIndex((tab) => tab.id === id);
  const rest = tabs.filter((tab) => tab.id !== id);
  if (rest.length === 0) {
    const fresh = { id: newId(), title: "", text: "" };
    return { tabs: [fresh], activeId: fresh.id };
  }
  const next = rest[Math.min(Math.max(index, 0), rest.length - 1)]!;
  return { tabs: rest, activeId: next.id };
}
