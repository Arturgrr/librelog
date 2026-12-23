import type { HomeScreen } from "~/shared/home-screen";
import type { Tab } from "~/store/zustand/tabs";

export type ListKind =
  | "notes"
  | "settings"
  | "contacts"
  | "templates"
  | "automations"
  | "dictations"
  | "captures";

/** The list each screen shows beside its content; the others use the whole width. */
export function listKindFor(
  tab: Pick<Tab, "type"> | null,
  home: HomeScreen,
): ListKind | null {
  switch (tab?.type) {
    case "sessions":
    case "notes":
    case "tag":
    case "folders":
      return "notes";
    case "empty":
      return home === "notes" ? "notes" : null;
    case "humans":
    case "organizations":
      return null;
    case "settings":
    case "contacts":
    case "templates":
    case "automations":
    case "dictations":
    case "captures":
      return tab.type;
    default:
      return null;
  }
}
