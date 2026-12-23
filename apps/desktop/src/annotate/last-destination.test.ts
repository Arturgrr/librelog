import { expect, it } from "vitest";

import type { FrontPlace } from "@anlg/plugin-dictation";

import { createLastDestinations } from "./last-destination";

const session = (window: string): FrontPlace => ({
  key: "app:org.gnome.ptyxis",
  app: "Terminal",
  title: `claude — ${window}`,
  target: { pid: 7, window },
});

it("suggests a place's last session for a day and never one that is gone", () => {
  let stored: string | null = null;
  let now = 1_000;
  const picks = createLastDestinations(
    {
      getItem: () => stored,
      setItem: (_, value) => {
        stored = value;
      },
    },
    () => now,
  );
  picks.remember("site:github.com", session("1"));
  picks.remember("site:localhost", session("2"));
  picks.remember("app:org.gnome.ptyxis", session("1"));
  expect(picks.suggest("app:org.gnome.ptyxis")).toBeNull();
  expect(picks.suggest("site:github.com")).toEqual(session("1"));

  picks.forget(session("1"));
  expect(picks.suggest("site:github.com")).toBeNull();
  expect(picks.suggest("site:localhost")).toEqual(session("2"));

  now += 24 * 60 * 60_000;
  expect(picks.suggest("site:localhost")).toBeNull();
});
