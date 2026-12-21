// Builds a problem report from the recent log with personal data removed, for
// the person to read and then paste or open as a prefilled GitHub issue.
// Nothing here sends anything anywhere.

export type SensitiveTerm = {
  value: string;
  kind: "title" | "name" | "organization";
};

// Shorter terms match ordinary words and log keywords too often to be useful.
const MIN_TERM_LENGTH = 3;

function escapeRegExp(value: string) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Each distinct term once, longest first so "Ana Souza" wins over "Ana". */
export function prepareTerms(terms: SensitiveTerm[]): SensitiveTerm[] {
  const seen = new Map<string, SensitiveTerm>();
  for (const term of terms) {
    const parts =
      term.kind === "name"
        ? [term.value, ...term.value.split(/\s+/)]
        : [term.value];
    for (const part of parts) {
      const value = part.trim();
      const key = value.toLowerCase();
      if (value.length < MIN_TERM_LENGTH || seen.has(key)) continue;
      seen.set(key, { value, kind: term.kind });
    }
  }
  return [...seen.values()].sort((a, b) => b.value.length - a.value.length);
}

const PATTERNS: [RegExp, string | ((match: string) => string)][] = [
  // Secrets first, before URL and path rules cut them into pieces.
  [/\bBearer\s+[A-Za-z0-9._~+/-]+=*/gi, "Bearer [secret]"],
  [
    /\b((?:api[_-]?key|token|secret|password|authorization)["']?\s*[:=]\s*["']?)[^\s"',;&]+/gi,
    "$1[secret]",
  ],
  [
    /\b(?:sk|pk|rk|gsk|xai|ghp|gho|github_pat)[-_][A-Za-z0-9_-]{12,}/g,
    "[secret]",
  ],
  [/\b[A-Za-z0-9_-]{40,}\b/g, "[secret]"],
  [/[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}/gi, "[email]"],
  // Keep the host, which says which provider failed, and drop the rest.
  [/\b(https?|wss?):\/\/([^/\s"'<>]+)[^\s"'<>)]*/gi, "$1://$2/[…]"],
  // Absolute paths keep only the extension, which tells what kind of file.
  [
    /(?:[A-Za-z]:\\|\\\\|~\/|\/(?=Users\/|home\/|Volumes\/|private\/|var\/|tmp\/|mnt\/|media\/|root\/|opt\/|Applications\/))[^\s"'<>|:*?]*/g,
    (match) => {
      const extension = match.match(/\.[A-Za-z0-9]{1,6}$/);
      return `[path]${extension ? extension[0] : ""}`;
    },
  ],
  [/\b(?:\d{1,3}\.){3}\d{1,3}\b/g, "[ip]"],
  [
    /((?:title|name|label|summary|text)["']?\s*[:=]\s*)"(?:[^"\\]|\\.)*"/gi,
    '$1"[text]"',
  ],
];

export function scrubText(text: string, terms: SensitiveTerm[]): string {
  let out = text;
  for (const term of terms) {
    out = out.replace(
      new RegExp(
        `(?<![\\p{L}\\p{N}])${escapeRegExp(term.value)}(?![\\p{L}\\p{N}])`,
        "giu",
      ),
      `[${term.kind}]`,
    );
  }
  for (const [pattern, replacement] of PATTERNS) {
    out =
      typeof replacement === "string"
        ? out.replace(pattern, replacement)
        : out.replace(pattern, replacement);
  }
  return out;
}

/** Log records that look like problems, plus the tail for context. */
export function selectLogLines(log: string, tail = 60): string[] {
  const lines = log.split("\n").filter((line) => line.trim() !== "");
  const recent = new Set(lines.slice(-tail));
  return lines.filter(
    (line) => recent.has(line) || /\b(ERROR|WARN|panic(?:ked)?)\b/i.test(line),
  );
}

export function buildCrashReport({
  device,
  log,
  terms,
}: {
  device: { appVersion: string; osVersion: string; arch: string };
  log: string | null;
  terms: SensitiveTerm[];
}): string {
  const prepared = prepareTerms(terms);
  const lines = log
    ? selectLogLines(log).map((line) => scrubText(line, prepared))
    : [];
  return [
    `Librelog ${device.appVersion}, OS ${device.osVersion}, ${device.arch}`,
    "",
    ...(lines.length > 0 ? lines : ["(no log lines)"]),
  ].join("\n");
}

// GitHub rejects very long URLs; keep the newest lines that fit.
const MAX_ISSUE_LOG_CHARS = 5_000;

export function trimForIssue(report: string, max = MAX_ISSUE_LOG_CHARS) {
  if (report.length <= max) return report;
  const [header, ...rest] = report.split("\n");
  const kept: string[] = [];
  let size = header.length + 2;
  for (let i = rest.length - 1; i >= 0; i--) {
    size += rest[i].length + 1;
    if (size > max) break;
    kept.unshift(rest[i]);
  }
  return [header, "[…]", ...kept].join("\n");
}
