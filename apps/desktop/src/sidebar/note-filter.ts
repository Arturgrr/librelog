import { create } from "zustand";

export type SidebarNoteFilter = "mine";
export type SidebarNotesGroupBy = "date" | "folder" | "tag";
export type SidebarNotesList = "notes" | "tags";
type SidebarNotesSortOrder = "newest" | "oldest";

type SidebarNotesState = {
  noteFilter: SidebarNoteFilter;
  folderFilter: string | null;
  /** Only notes with this tag, or one of its subtags. */
  tagFilter: string | null;
  list: SidebarNotesList;
  groupBy: SidebarNotesGroupBy;
  sortOrder: SidebarNotesSortOrder;
  setView: (
    noteFilter: SidebarNoteFilter,
    folderFilter?: string | null,
  ) => void;
  setTagFilter: (tagFilter: string | null) => void;
  setList: (list: SidebarNotesList) => void;
  setGroupBy: (groupBy: SidebarNotesGroupBy) => void;
  setSortOrder: (sortOrder: SidebarNotesSortOrder) => void;
};

const defaultSidebarNotes = {
  noteFilter: "mine" as const,
  folderFilter: null,
  tagFilter: null,
  list: "notes" as const,
  groupBy: "date" as const,
  sortOrder: "newest" as const,
};

export const useSidebarNotes = create<SidebarNotesState>((set) => ({
  ...defaultSidebarNotes,
  setView: (noteFilter, folderFilter) =>
    set({
      noteFilter,
      folderFilter: folderFilter ?? null,
    }),
  setTagFilter: (tagFilter) => set({ tagFilter }),
  setList: (list) => set({ list }),
  setGroupBy: (groupBy) => set({ groupBy }),
  setSortOrder: (sortOrder) => set({ sortOrder }),
}));

export function resetSidebarNotes() {
  useSidebarNotes.setState({ ...defaultSidebarNotes });
}

export function folderIdForNewNote(
  noteFilter: SidebarNoteFilter,
  folderFilter: string | null,
): string | undefined {
  if (noteFilter !== "mine" || folderFilter === null) {
    return undefined;
  }

  return folderFilter;
}

export function encodeNotesView(folderFilter: string | null): string {
  if (folderFilter !== null) {
    return `folder:${folderFilter}`;
  }

  return "mine";
}

export function decodeNotesView(value: string): {
  noteFilter: SidebarNoteFilter;
  folderFilter: string | null;
} {
  if (value.startsWith("folder:")) {
    return { noteFilter: "mine", folderFilter: value.slice("folder:".length) };
  }

  return { noteFilter: "mine", folderFilter: null };
}
