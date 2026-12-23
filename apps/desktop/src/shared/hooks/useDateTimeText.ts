import { useLingui } from "@lingui/react/macro";

import { useConfigValue } from "~/shared/config";

/** A time as Settings says to show it, on its own or with its date. */
function useDateText(options: Intl.DateTimeFormatOptions) {
  const { i18n } = useLingui();
  const hour12 = !useConfigValue("use_24_hour_time");
  return (value: string | number | null | undefined) => {
    const date = new Date(value ?? Number.NaN);
    return Number.isNaN(date.getTime())
      ? ""
      : i18n.date(date, { ...options, timeStyle: "short", hour12 });
  };
}

/** A date and time in the app's language; empty when it isn't one. */
export function useDateTimeText() {
  return useDateText({ dateStyle: "medium" });
}

/** Only the time; empty when it isn't one. */
export function useTimeText() {
  return useDateText({});
}
