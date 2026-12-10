export type DocSection = {
  /** The page's path in the docs, such as `dictation`. */
  page: string;
  /** The page title, then the section heading. */
  heading: string;
  text: string;
};

// The user docs, bundled with the app so help works offline.
const DOC_PAGES = import.meta.glob<string>("../../../../../docs/**/*.mdx", {
  query: "?raw",
  import: "default",
});

const STOP_WORDS = new Set(
  "the and for with how can you your what when where does this that from into are use using about librelog not but its get set".split(
    " ",
  ),
);

/** Splits an MDX page into sections at its `##` headings, without markup. */
export function splitDocPage(page: string, source: string): DocSection[] {
  let body = source;
  let title = page;
  const frontmatter = /^---\n([\s\S]*?)\n---\n?/.exec(body);
  if (frontmatter) {
    body = body.slice(frontmatter[0].length);
    const named = /^title:\s*["']?(.+?)["']?\s*$/m.exec(frontmatter[1]);
    if (named) title = named[1];
  }
  const sections: DocSection[] = [];
  let heading = title;
  let lines: string[] = [];
  const flush = () => {
    const text = lines
      .join("\n")
      .replace(/^import .*$/gm, "")
      .replace(/<\/?[A-Za-z][^>]*>/g, "")
      .replace(/\n{3,}/g, "\n\n")
      .trim();
    if (text) sections.push({ page, heading, text });
    lines = [];
  };
  for (const line of body.split("\n")) {
    const match = /^#{1,3}\s+(.+)$/.exec(line);
    if (match) {
      flush();
      heading = `${title} › ${match[1].trim()}`;
    } else {
      lines.push(line);
    }
  }
  flush();
  return sections;
}

function words(text: string) {
  return text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter((word) => word.length > 2 && !STOP_WORDS.has(word));
}

// Plural and verb endings, so "shortcuts" finds "shortcut".
const stem = (word: string) => word.replace(/(?:ing|ed|es|s)$/u, "");

/**
 * The sections that best answer `question`, best first, until `budget`
 * characters are used. A word is worth more the fewer sections hold it, and
 * more again in a heading.
 */
export function findDocSections(
  sections: DocSection[],
  question: string,
  budget: number,
) {
  const asked = [...new Set(words(question).map(stem))];
  if (asked.length === 0) return [];
  const indexed = sections.map((section) => ({
    section,
    heading: new Set(words(section.heading).map(stem)),
    body: words(section.text).map(stem),
  }));
  const holding = new Map(
    asked.map((word) => [
      word,
      indexed.filter(
        (entry) => entry.heading.has(word) || entry.body.includes(word),
      ).length,
    ]),
  );
  const scored = indexed
    .map((entry) => {
      let score = 0;
      for (const word of asked) {
        const count = holding.get(word) ?? 0;
        if (count === 0) continue;
        const weight = Math.log(1 + sections.length / count);
        const hits = entry.body.filter((other) => other === word).length;
        score +=
          weight * (Math.min(hits, 5) + (entry.heading.has(word) ? 3 : 0));
      }
      return { section: entry.section, score };
    })
    .filter((entry) => entry.score > 0)
    .sort((a, b) => b.score - a.score);

  const picked: DocSection[] = [];
  let used = 0;
  for (const { section } of scored) {
    const size = section.text.length + section.heading.length;
    if (used + size > budget) {
      if (picked.length === 0 && budget > 200) {
        picked.push({ ...section, text: section.text.slice(0, budget - 200) });
      }
      continue;
    }
    picked.push(section);
    used += size;
  }
  return picked;
}

let loaded: Promise<DocSection[]> | null = null;

/** Every section of the bundled docs, loaded on first use. */
export function loadDocSections() {
  loaded ??= Promise.all(
    Object.entries(DOC_PAGES).map(async ([path, load]) => {
      const page = path.replace(/^.*\/docs\//, "").replace(/\.mdx$/, "");
      return splitDocPage(page, await load());
    }),
  ).then((pages) => pages.flat());
  return loaded;
}
