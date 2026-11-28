import { describe, expect, test } from "vitest";

import { resolveConfigValue, resolveDictionaryEntries } from ".";

import type { StoredSettingValues } from "~/settings/queries";
import type { SettingKey } from "~/settings/schema";
import { dictionaryEntriesSettings } from "~/stt/keywords";

const cases = [
  {
    name: "uses legacy don't-save when audio retention is missing",
    key: "audio_retention",
    values: { save_recordings: false },
    expected: "none",
  },
  {
    name: "keeps explicit audio retention over legacy save_recordings",
    key: "audio_retention",
    values: { save_recordings: false, audio_retention: "oneMonth" },
    expected: "oneMonth",
  },
  {
    name: "parses stored array values without exposing malformed entries",
    key: "spoken_languages",
    values: { spoken_languages: '["en",2,"ko"]' },
    expected: ["en", "ko"],
  },
  {
    name: "keeps recording disclosure auto-post off until explicitly enabled",
    key: "consent_auto_send_chat",
    values: {},
    expected: false,
  },
  {
    name: "keeps automatic updates on until explicitly disabled",
    key: "automatic_updates",
    values: {},
    expected: true,
  },
  {
    name: "keeps remember speakers on until explicitly disabled",
    key: "remember_speakers",
    values: {},
    expected: true,
  },
  {
    name: "respects an explicit remember speakers opt-out",
    key: "remember_speakers",
    values: { remember_speakers: false },
    expected: false,
  },
  {
    name: "migrates the single legacy dictation shortcut into the list",
    key: "dictation_shortcuts",
    values: { dictation_shortcut: "Control+Alt+KeyD" },
    expected: ["Control+Alt+KeyD"],
  },
  {
    name: "prefers the dictation shortcut list over the legacy shortcut",
    key: "dictation_shortcuts",
    values: {
      dictation_shortcut: "Control+Alt+KeyD",
      dictation_shortcuts: '["Fn","Control+Alt+KeyD"]',
    },
    expected: ["Fn", "Control+Alt+KeyD"],
  },
  {
    name: "uses disabled legacy bounce preferences for the general setting",
    key: "notification_bounce",
    values: {
      notification_bounce_summary: true,
      notification_bounce_transcript: false,
    },
    expected: false,
  },
  {
    name: "prefers the explicit general bounce preference",
    key: "notification_bounce",
    values: {
      notification_bounce: true,
      notification_bounce_summary: false,
    },
    expected: true,
  },
  {
    name: "drops malformed dictation replacements instead of typing them",
    key: "personalization_dictionary_replacements",
    values: {
      personalization_dictionary_replacements:
        '[{"from":"work mail","to":"a@b.c"},{"from":" ","to":"x"},{"to":"y"}]',
    },
    expected: [{ from: "work mail", to: "a@b.c" }],
  },
  {
    name: "reads unreadable context exclusions as null so context is denied",
    key: "dictation_context_exclusions",
    values: { dictation_context_exclusions: '{"apps":"Slack"}' },
    expected: null,
  },
] satisfies Array<{
  name: string;
  key: SettingKey;
  values: StoredSettingValues["values"];
  expected: unknown;
}>;

describe("resolveConfigValue", () => {
  test.each(cases)("$name", ({ key, values, expected }) => {
    expect(
      resolveConfigValue(key, {
        values,
        hasValues: new Set(Object.keys(values) as SettingKey[]),
      }),
    ).toEqual(expected);
  });
});

describe("resolveDictionaryEntries", () => {
  const resolve = (values: StoredSettingValues["values"]) =>
    resolveDictionaryEntries({
      values,
      hasValues: new Set(Object.keys(values) as SettingKey[]),
    });

  test("reads a Dictionary saved by older builds as terms without spellings", () => {
    expect(
      resolve({ personalization_dictionary_terms: '["Librelog","Char"]' }),
    ).toEqual([
      { term: "Librelog", soundsLike: [] },
      { term: "Char", soundsLike: [] },
    ]);
  });

  test("joins misheard spellings to their terms, also from entries in the terms list", () => {
    expect(
      resolve({
        personalization_dictionary_terms: JSON.stringify([
          "Arturgrr",
          { term: "Supabase", soundsLike: ["supa base"] },
        ]),
        personalization_dictionary_sounds_like: JSON.stringify([
          { term: "arturgrr", soundsLike: ["arthur gr", " Arthur  GR ", 3] },
          { term: "Removed", soundsLike: ["gone"] },
        ]),
      }),
    ).toEqual([
      { term: "Arturgrr", soundsLike: ["arthur gr"] },
      { term: "Supabase", soundsLike: ["supa base"] },
    ]);
  });

  test("stores the terms as the strings older builds read", () => {
    const entries = [
      { term: "Arturgrr", soundsLike: ["arthur gr"] },
      { term: "Char", soundsLike: [] },
    ];
    const stored = dictionaryEntriesSettings(entries);
    expect(JSON.parse(stored.personalization_dictionary_terms)).toEqual([
      "Arturgrr",
      "Char",
    ]);
    expect(resolve(stored)).toEqual(entries);
  });
});
