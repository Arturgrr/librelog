import { useConfigValue } from "~/shared/config";

export const HOME_SCREENS = ["tasks", "notes", "last"] as const;
export type HomeScreen = (typeof HOME_SCREENS)[number];

export function homeScreen(value: string): HomeScreen {
  return HOME_SCREENS.find((screen) => screen === value) ?? "tasks";
}

/** What the empty tab shows; the last screen open is brought back at startup. */
export function useHomeScreen(): "tasks" | "notes" {
  return homeScreen(useConfigValue("home_screen")) === "notes"
    ? "notes"
    : "tasks";
}
