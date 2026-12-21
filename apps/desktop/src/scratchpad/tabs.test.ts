import { describe, expect, test } from "vitest";

import {
  closeScratchpadTab,
  parseScratchpadTabs,
  scratchpadTabLabel,
} from "./tabs";

const newId = () => "new";

describe("scratchpad tabs", () => {
  test("always has a tab to type in", () => {
    expect(parseScratchpadTabs(undefined, newId)).toEqual([
      { id: "new", title: "", text: "" },
    ]);
    expect(parseScratchpadTabs("not json", newId)).toHaveLength(1);
    expect(parseScratchpadTabs('[{"title":"no id"}]', newId)[0]!.id).toBe(
      "new",
    );
  });

  test("keeps stored tabs", () => {
    expect(
      parseScratchpadTabs('[{"id":"a","title":"","text":"hi"}]', newId),
    ).toEqual([{ id: "a", title: "", text: "hi" }]);
  });

  test("names a tab by its title, else its first line", () => {
    expect(
      scratchpadTabLabel({ id: "a", title: "", text: "\n Groceries\nmilk" }),
    ).toBe("Groceries");
    expect(scratchpadTabLabel({ id: "a", title: "Ideas", text: "x" })).toBe(
      "Ideas",
    );
    expect(scratchpadTabLabel({ id: "a", title: "", text: " " })).toBeNull();
  });

  test("closing a tab shows its neighbor, or a fresh one", () => {
    const tabs = ["a", "b", "c"].map((id) => ({ id, title: "", text: "" }));
    expect(closeScratchpadTab(tabs, "c", newId).activeId).toBe("b");
    expect(closeScratchpadTab(tabs, "a", newId).activeId).toBe("b");
    expect(closeScratchpadTab([tabs[0]!], "a", newId)).toEqual({
      tabs: [{ id: "new", title: "", text: "" }],
      activeId: "new",
    });
  });
});
