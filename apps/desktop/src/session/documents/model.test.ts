import { describe, expect, test } from "vitest";

import {
  MAX_DOCUMENT_VERSIONS,
  parseGeneratedDocuments,
  withDocumentVersion,
} from "./model";

const version = (id: string) => ({ id, at: "2026-12-21T10:00:00Z", text: id });

describe("generated documents", () => {
  test("reads stored versions and skips anything unreadable", () => {
    expect(
      parseGeneratedDocuments(
        JSON.stringify({
          memo: [version("a"), { id: 1 }],
          unknown: [version("b")],
          follow_up: "nope",
        }),
      ),
    ).toEqual({ memo: [version("a")] });
    expect(parseGeneratedDocuments("not json")).toEqual({});
    expect(parseGeneratedDocuments(null)).toEqual({});
  });

  test("keeps the newest versions, dropping the oldest", () => {
    let documents = {};
    for (let index = 0; index <= MAX_DOCUMENT_VERSIONS; index++) {
      documents = withDocumentVersion(documents, "memo", version(`${index}`));
    }
    const memo = parseGeneratedDocuments(documents).memo!;
    expect(memo).toHaveLength(MAX_DOCUMENT_VERSIONS);
    expect(memo[0]!.id).toBe("1");
    expect(memo[memo.length - 1]!.id).toBe(`${MAX_DOCUMENT_VERSIONS}`);
  });
});
