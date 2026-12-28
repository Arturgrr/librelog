import { create } from "zustand";

import { movedFolder } from "./names";

import { type TemplateIcon } from "~/templates/template-icon";

export const useFolderSelection = create<{
  selectedPath: string | null;
  iconOverrides: Record<string, TemplateIcon>;
  setSelectedPath: (path: string | null) => void;
  setIconOverride: (path: string, icon: TemplateIcon) => void;
  /** The folder and what is in it moved, or are gone when `to` is null. */
  followFolder: (from: string, to: string | null) => void;
}>((set) => ({
  selectedPath: null,
  iconOverrides: {},
  setSelectedPath: (selectedPath) => set({ selectedPath }),
  setIconOverride: (path, icon) =>
    set((state) => ({
      iconOverrides: { ...state.iconOverrides, [path]: icon },
    })),
  followFolder: (from, to) =>
    set((state) => ({
      selectedPath:
        state.selectedPath && movedFolder(state.selectedPath, from, to),
      iconOverrides: Object.fromEntries(
        Object.entries(state.iconOverrides).flatMap(([path, icon]) => {
          const moved = movedFolder(path, from, to);
          return moved === null ? [] : [[moved, icon]];
        }),
      ),
    })),
}));

export function useActiveFolderPath(folders: string[]): string | null {
  const selectedPath = useFolderSelection((state) => state.selectedPath);
  return selectedPath ?? folders[0] ?? null;
}
