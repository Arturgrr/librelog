const TAG_NAME =
  /^[\p{L}_][\p{L}\p{N}_-]*(?:\/[\p{L}\p{N}_][\p{L}\p{N}_-]*)*$/u;

/** A tag as it is kept: lower case, spaces as `-`, subtags after `/`. */
export function normalizeTagName(value: string): string | null {
  const name = value
    .trim()
    .replace(/^#/, "")
    .toLowerCase()
    .split("/")
    .map((part) => part.trim().replace(/\s+/g, "-"))
    .filter(Boolean)
    .join("/");
  return TAG_NAME.test(name) ? name : null;
}

export function isUnderTag(tag: string, parent: string): boolean {
  return tag === parent || tag.startsWith(`${parent}/`);
}

export function hasTag(
  tags: readonly string[] | undefined,
  tag: string,
): boolean {
  return tags?.some((name) => isUnderTag(name, tag)) ?? false;
}

export function splitTagName(tag: string): { path: string; name: string } {
  const slash = tag.lastIndexOf("/");
  return { path: tag.slice(0, slash + 1), name: tag.slice(slash + 1) };
}

/** `tag` with `from` at its start turned into `to`. */
export function moveTagName(tag: string, from: string, to: string): string {
  return isUnderTag(tag, from) ? `${to}${tag.slice(from.length)}` : tag;
}

export type TagNode = { path: string; count: number; hasChildren: boolean };

/** By segment, so a parent always comes right before its children. */
function compareTagPaths(left: string, right: string): number {
  const other = right.split("/");
  for (const [index, part] of left.split("/").entries()) {
    if (other[index] === undefined) return 1;
    const order = part.localeCompare(other[index]);
    if (order !== 0) return order;
  }
  return left.length - right.length;
}

/** Every tag with the ones above it, and how many notes each reaches. */
export function buildTagTree(
  uses: readonly { tag: string; noteId: string | null }[],
): TagNode[] {
  const notes = new Map<string, Set<string>>();
  for (const { tag, noteId } of uses) {
    const parts = tag.split("/");
    for (let end = 1; end <= parts.length; end++) {
      const path = parts.slice(0, end).join("/");
      const ids = notes.get(path) ?? new Set();
      if (noteId) ids.add(noteId);
      notes.set(path, ids);
    }
  }
  const paths = [...notes.keys()].sort(compareTagPaths);
  return paths.map((path) => ({
    path,
    count: notes.get(path)!.size,
    hasChildren: paths.some((other) => other.startsWith(`${path}/`)),
  }));
}

/** Tags written almost alike, or the same name at two places in the tree. */
export function findSimilarTags(
  tree: readonly TagNode[],
): { from: string; to: string } | null {
  const plain = (name: string) =>
    name
      .normalize("NFD")
      .replace(/[\u0300-\u036f_-]/g, "")
      .replace(/s$/, "");
  for (const [index, left] of tree.entries()) {
    for (const right of tree.slice(index + 1)) {
      if (isUnderTag(right.path, left.path)) continue;
      const names = [left, right].map(({ path }) =>
        plain(splitTagName(path).name),
      );
      if (names[0]!.length < 3 || names[0] !== names[1]) continue;
      const [from, to] =
        left.path.includes("/") === right.path.includes("/")
          ? left.count < right.count
            ? [left, right]
            : [right, left]
          : left.path.includes("/")
            ? [right, left]
            : [left, right];
      return { from: from!.path, to: to!.path };
    }
  }
  return null;
}
