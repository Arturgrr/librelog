import { create } from "zustand";

import type { ActionItemGroupBy } from "./queries";

/** Kept while the app runs, so a visit to a note doesn't reset the screen. */
export const useTasksView = create<{
  groupBy: ActionItemGroupBy;
  mine: boolean;
  /** Only tasks in one of these folders or their subfolders; all when empty. */
  folders: string[];
}>(() => ({ groupBy: "due", mine: false, folders: [] }));
