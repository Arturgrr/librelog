import { create } from "zustand";

/** What is open on the screens that list dictations and captures. */
export const useLibrarySelection = create<{
  dictationId: string | null;
  captureId: string | null;
}>(() => ({ dictationId: null, captureId: null }));
