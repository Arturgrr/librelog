import { describe, expect, it } from "vitest";

import {
  startTeaching,
  takeTaughtDictation,
  taughtSpelling,
  useTeachPronunciation,
} from "./teach";

describe("taughtSpelling", () => {
  it("keeps what the model wrote for the term", () => {
    expect(taughtSpelling("Librelog", "Libre log.")).toBe("Libre log");
    expect(taughtSpelling("Nguyễn", " win ")).toBe("win");
  });

  it("learns nothing when the model already wrote the term or a sentence", () => {
    expect(taughtSpelling("Librelog", "librelog!")).toBeNull();
    expect(taughtSpelling("Librelog", "…")).toBeNull();
    expect(
      taughtSpelling("Librelog", "this is a whole sentence and not a name"),
    ).toBeNull();
  });
});

describe("takeTaughtDictation", () => {
  it("takes only the next dictation while teaching", () => {
    expect(takeTaughtDictation("hello")).toBe(false);
    startTeaching("Librelog");
    expect(takeTaughtDictation("Libre log")).toBe(true);
    expect(useTeachPronunciation.getState().heard).toEqual({
      term: "Librelog",
      text: "Libre log",
    });
    expect(takeTaughtDictation("again")).toBe(false);
  });
});
