// Which agent session the last annotation of an app or website was pasted
// into, so the next one of the same place suggests it first. Ported from Hex
// (MIT, © 2026 Christopher Langton) at 96d8ed31:
// `src/capture_host/routing/last_pick.rs`. Only a suggestion: nothing is ever
// sent without a click. Librelog's sessions are the windows annotations are
// pasted into; whether one is still open is checked as it is pasted into.

import type { FrontPlace } from "@anlg/plugin-dictation";

export const DESTINATIONS_KEY = "librelog-annotate-destinations";
const KEPT_MS = 24 * 60 * 60_000;
const MOST = 200;

type Picks = Record<string, { at: number; destination: FrontPlace }>;

export function createLastDestinations(
  storage: Pick<Storage, "getItem" | "setItem">,
  now: () => number = Date.now,
) {
  const read = (): Picks => {
    try {
      const picks: unknown = JSON.parse(
        storage.getItem(DESTINATIONS_KEY) ?? "{}",
      );
      if (!picks || typeof picks !== "object") return {};
      return Object.fromEntries(
        Object.entries(picks as Picks).filter(
          ([, pick]) =>
            now() - pick.at < KEPT_MS && Boolean(pick.destination?.target),
        ),
      );
    } catch {
      return {};
    }
  };
  const write = (picks: Picks) =>
    storage.setItem(
      DESTINATIONS_KEY,
      JSON.stringify(
        Object.fromEntries(
          Object.entries(picks)
            .sort(([, a], [, b]) => b.at - a.at)
            .slice(0, MOST),
        ),
      ),
    );

  return {
    /** An annotation of `source` went into `destination`. */
    remember(source: string, destination: FrontPlace) {
      // Pasting back into the app annotated says nothing about a session.
      if (source === destination.key) return;
      write({ ...read(), [source]: { at: now(), destination } });
    },
    suggest(source: string): FrontPlace | null {
      return read()[source]?.destination ?? null;
    },
    /** The window is gone: it is not suggested for any place again. */
    forget(destination: FrontPlace) {
      const { pid, window } = destination.target;
      write(
        Object.fromEntries(
          Object.entries(read()).filter(
            ([, pick]) =>
              pick.destination.target.pid !== pid ||
              pick.destination.target.window !== window,
          ),
        ),
      );
    },
  };
}
