import { useCallback, useState } from "react";
import { useHotkeys } from "react-hotkeys-hook";

import { setWebviewState } from "~/shared/webview-state";

const EXPANDED_KEY = "librelog:sidebar-expanded";

/** The primary sidebar: expanded shows labels, collapsed is a rail of icons. */
export function useLeftSidebar() {
  const [preferredExpanded, setPreferredExpanded] = useState(
    () => window.localStorage.getItem(EXPANDED_KEY) !== "false",
  );
  const [autoCollapsed, setAutoCollapsed] = useState(false);
  const expanded = preferredExpanded && !autoCollapsed;
  const setExpanded = useCallback((value: boolean) => {
    setWebviewState(EXPANDED_KEY, String(value));
    setPreferredExpanded(value);
    setAutoCollapsed(false);
  }, []);
  const toggleExpanded = useCallback(
    () => setExpanded(!expanded),
    [expanded, setExpanded],
  );

  useHotkeys(
    "mod+\\",
    toggleExpanded,
    {
      preventDefault: true,
      enableOnFormTags: true,
      enableOnContentEditable: true,
    },
    [toggleExpanded],
  );

  return {
    expanded,
    autoCollapsed,
    setExpanded,
    setAutoCollapsed,
    toggleExpanded,
  };
}
