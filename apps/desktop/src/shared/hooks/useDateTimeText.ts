import { useLingui } from "@lingui/react/macro";

/** A date and time in the app's language; empty when it isn't one. */
export function useDateTimeText() {
  const { i18n } = useLingui();
  return (value: string | number | null | undefined) => {
    const date = new Date(value ?? Number.NaN);
    return Number.isNaN(date.getTime())
      ? ""
      : i18n.date(date, { dateStyle: "medium", timeStyle: "short" });
  };
}
