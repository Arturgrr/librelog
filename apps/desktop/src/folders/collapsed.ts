import { create } from "zustand";

import { movedFolders } from "./names";

import { setWebviewState } from "~/shared/webview-state";

const COLLAPSED_KEY = "librelog:collapsed-folders";

function save(paths: string[]) {
  setWebviewState(COLLAPSED_KEY, JSON.stringify(paths));
  return { paths };
}

/** The folders shown closed in the sidebar. */
export const useCollapsedFolders = create<{
  paths: string[];
  toggle: (path: string) => void;
  follow: (from: string, to: string | null) => void;
}>((set) => ({
  paths: read(),
  toggle: (path) =>
    set(({ paths }) =>
      save(
        paths.includes(path)
          ? paths.filter((item) => item !== path)
          : [...paths, path],
      ),
    ),
  follow: (from, to) => set(({ paths }) => save(movedFolders(paths, from, to))),
}));

function read(): string[] {
  try {
    const value: unknown = JSON.parse(
      window.localStorage.getItem(COLLAPSED_KEY) ?? "[]",
    );
    return Array.isArray(value)
      ? value.filter((item) => typeof item === "string")
      : [];
  } catch {
    return [];
  }
}
