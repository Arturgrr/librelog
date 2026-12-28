import { create } from "zustand";

import { setWebviewState } from "~/shared/webview-state";

const WIDTH_KEY = "librelog:list-width";
export const DEFAULT_LIST_WIDTH_PX = 252;
export const LIST_PANEL_MIN_WIDTH_PX = 200;
export const MAX_LIST_WIDTH_PX = 360;
// Dragging the edge this far in closes the list.
const CLOSE_WIDTH_PX = 120;

export const useListPanel = create<{ width: number; closed: boolean }>(() => ({
  width: storedWidth(),
  closed: false,
}));

function storedWidth() {
  const width = Number(window.localStorage.getItem(WIDTH_KEY));
  return width >= LIST_PANEL_MIN_WIDTH_PX && width <= MAX_LIST_WIDTH_PX
    ? width
    : DEFAULT_LIST_WIDTH_PX;
}

export function saveListWidth(width: number) {
  useListPanel.setState({ width });
  setWebviewState(WIDTH_KEY, String(width));
}

export function clampListWidth(width: number): number | null {
  if (width < CLOSE_WIDTH_PX) return null;
  return Math.round(
    Math.min(MAX_LIST_WIDTH_PX, Math.max(LIST_PANEL_MIN_WIDTH_PX, width)),
  );
}
