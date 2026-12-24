import { describe, expect, it } from "vitest";

import {
  buildTagTree,
  findSimilarTags,
  hasTag,
  moveTagName,
  normalizeTagName,
} from "./names";

describe("tag names", () => {
  it("keeps one spelling per tag", () => {
    expect(normalizeTagName(" #Projeto/Novo Checkout/ ")).toBe(
      "projeto/novo-checkout",
    );
    expect(normalizeTagName("123")).toBeNull();
    expect(normalizeTagName("#")).toBeNull();
    expect(normalizeTagName("a#b")).toBeNull();
  });

  it("counts a parent without mistaking a tag that only starts alike", () => {
    expect(hasTag(["projeto/checkout"], "projeto")).toBe(true);
    expect(hasTag(["projetos"], "projeto")).toBe(false);
    expect(moveTagName("projeto/a", "projeto", "x/y")).toBe("x/y/a");
    expect(moveTagName("projetos", "projeto", "x")).toBe("projetos");
  });

  it("lists parents that no note has, counting each note once", () => {
    expect(
      buildTagTree([
        { tag: "projeto/checkout", noteId: "1" },
        { tag: "projeto/busca", noteId: "1" },
        { tag: "projeto-x", noteId: "2" },
        { tag: "ideia", noteId: null },
      ]),
    ).toEqual([
      { path: "ideia", count: 0, hasChildren: false },
      { path: "projeto", count: 1, hasChildren: true },
      { path: "projeto/busca", count: 1, hasChildren: false },
      { path: "projeto/checkout", count: 1, hasChildren: false },
      { path: "projeto-x", count: 1, hasChildren: false },
    ]);
  });

  it("suggests joining the loose tag into the nested one", () => {
    const tree = buildTagTree([
      { tag: "pagamento", noteId: "1" },
      { tag: "tema/pagamentos", noteId: "2" },
    ]);
    expect(findSimilarTags(tree)).toEqual({
      from: "pagamento",
      to: "tema/pagamentos",
    });
  });
});
