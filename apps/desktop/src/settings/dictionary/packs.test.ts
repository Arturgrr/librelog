import { describe, expect, it } from "vitest";

import {
  addPack,
  countTermUsage,
  dictionaryItemsSettings,
  type DictionaryPack,
  mergeDictionaryItems,
  packCoverage,
  removePack,
  toggleDictionaryItem,
} from "./packs";

const pack = {
  id: "test",
  name: { id: "test" },
  terms: ["GitHub", "Kubernetes", "OAuth"],
} as DictionaryPack;

describe("dictionary items", () => {
  it("keeps turned-off terms apart, so readers of the terms skip them", () => {
    const items = toggleDictionaryItem(
      [
        { term: "Librelog", soundsLike: ["libre log"] },
        { term: "Artur", soundsLike: [] },
      ],
      "Librelog",
      true,
    );
    const settings = dictionaryItemsSettings(items);
    expect(JSON.parse(settings.personalization_dictionary_terms)).toEqual([
      "Artur",
    ]);
    expect(JSON.parse(settings.personalization_dictionary_disabled)).toEqual([
      { term: "Librelog", soundsLike: ["libre log"] },
    ]);

    expect(
      mergeDictionaryItems(
        [{ term: "Artur", soundsLike: [] }],
        settings.personalization_dictionary_disabled,
      ),
    ).toEqual([
      { term: "Artur", soundsLike: [] },
      { term: "Librelog", soundsLike: ["libre log"], disabled: true },
    ]);
  });

  it("lets a term that is on win over its turned-off copy", () => {
    expect(
      mergeDictionaryItems(
        [{ term: "librelog", soundsLike: [] }],
        JSON.stringify([{ term: "Librelog", soundsLike: [] }]),
      ),
    ).toEqual([{ term: "librelog", soundsLike: [] }]);
  });
});

describe("countTermUsage", () => {
  it("counts each dictation once, by whole word or misheard spelling", () => {
    const counts = countTermUsage(
      [
        { term: "Git", soundsLike: [] },
        { term: "Librelog", soundsLike: ["libre log"] },
        { term: "C++", soundsLike: [] },
      ],
      [
        "Pushed to git, then git again",
        "GitHub is not Git",
        "I said libre log",
        "Librelog and C++",
        "nothing here",
      ],
    );
    expect(counts.get("git")).toBe(2);
    expect(counts.get("librelog")).toBe(2);
    expect(counts.get("c++")).toBe(1);
  });
});

describe("packs", () => {
  it("adds the missing terms within the limit and counts coverage", () => {
    const items = [{ term: "github", soundsLike: [], disabled: true }];
    const added = addPack(items, pack, 3);
    expect(added.map((item) => item.term)).toEqual([
      "github",
      "Kubernetes",
      "OAuth",
    ]);
    expect(added[0].disabled).toBe(true);
    expect(addPack(items, pack, 2)).toHaveLength(2);
    expect(packCoverage(pack, added)).toBe(3);
  });

  it("removes the pack's terms but keeps ones given spellings since", () => {
    const items = [
      { term: "GitHub", soundsLike: ["git hub"] },
      { term: "Kubernetes", soundsLike: [] },
      { term: "Mine", soundsLike: [] },
    ];
    expect(removePack(items, pack).map((item) => item.term)).toEqual([
      "GitHub",
      "Mine",
    ]);
  });
});
