import { findLocalizedChangelog } from "@anlg/changelog";

const CHANGELOG_DIR = "../../../../packages/changelog/content/desktop/";

const globbed = import.meta.glob<string>(
  [
    "../../../../packages/changelog/content/desktop/*.md",
    "../../../../packages/changelog/content/desktop/*/*.md",
  ],
  { query: "?raw", import: "default" },
);

// Keyed by path relative to content/desktop: `<version>.md` for English,
// `<locale>/<version>.md` for a translation.
export const bundledChangelogs = Object.fromEntries(
  Object.entries(globbed).map(([path, load]) => [
    path.slice(CHANGELOG_DIR.length),
    load,
  ]),
);

export async function loadBundledChangelog(
  version: string,
  locale: string,
): Promise<{ locale: string; raw: string } | null> {
  const found = findLocalizedChangelog(bundledChangelogs, version, locale);
  return found ? { locale: found.locale, raw: await found.file() } : null;
}

function compareVersionsDescending(a: string, b: string) {
  const [aRelease, aPre] = a.split("-", 2);
  const [bRelease, bPre] = b.split("-", 2);
  const parts = (value: string) =>
    value.split(".").map((part) => Number(part) || 0);
  const aParts = parts(aRelease!);
  const bParts = parts(bRelease!);
  for (let i = 0; i < Math.max(aParts.length, bParts.length); i++) {
    const diff = (bParts[i] ?? 0) - (aParts[i] ?? 0);
    if (diff !== 0) return diff;
  }
  if (aPre === bPre) return 0;
  if (aPre === undefined) return -1;
  if (bPre === undefined) return 1;
  return bPre.localeCompare(aPre, "en", { numeric: true });
}

/** Every version with bundled release notes, newest first. */
export const releaseNoteVersions = Object.keys(bundledChangelogs)
  .filter((path) => !path.includes("/") && path !== "AGENTS.md")
  .map((path) => path.slice(0, -".md".length))
  .sort(compareVersionsDescending);
