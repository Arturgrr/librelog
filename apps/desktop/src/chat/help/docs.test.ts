import { describe, expect, it } from "vitest";

import { findDocSections, splitDocPage } from "./docs";

const DICTATION = `---
title: "Dictation"
---

import { Note } from "./components";

Dictation types what you say into any app.

## Change the dictation shortcut

Open Settings › Dictation and record a new shortcut.

## Languages

<Note>Pick the languages you speak.</Note>
`;

const MEETINGS = `---
title: Meetings
---

## Start a meeting

Click New meeting to record.
`;

describe("help docs", () => {
  it("answers a question with the matching section, without MDX markup", () => {
    const sections = [
      ...splitDocPage("dictation", DICTATION),
      ...splitDocPage("meetings", MEETINGS),
    ];

    const [first] = findDocSections(
      sections,
      "How do I change my dictation shortcuts?",
      2_000,
    );

    expect(first).toEqual({
      page: "dictation",
      heading: "Dictation › Change the dictation shortcut",
      text: "Open Settings › Dictation and record a new shortcut.",
    });
    expect(sections.find((s) => s.heading.endsWith("Languages"))?.text).toBe(
      "Pick the languages you speak.",
    );
  });
});
