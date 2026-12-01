import { describe, expect, it } from "vitest";

import { buildIcs, buildMailtoUrl, parseEventDraft } from "./drafts";

describe("buildMailtoUrl", () => {
  it("encodes the draft and cuts a body too long for a mail link", () => {
    const short = buildMailtoUrl({
      to: ["ana@example.com", "bo@example.com"],
      subject: "Next steps & owners",
      body: "Hi,\nSee you Friday?",
    });
    expect(short).toEqual({
      url: "mailto:ana@example.com,bo@example.com?subject=Next%20steps%20%26%20owners&body=Hi%2C%0D%0ASee%20you%20Friday%3F",
      truncated: false,
    });

    const long = buildMailtoUrl(
      { to: ["ana@example.com"], subject: "Recap", body: "é".repeat(2_000) },
      500,
    );
    expect(long.truncated).toBe(true);
    expect(long.url.length).toBeLessThanOrEqual(500);
    expect(decodeURIComponent(long.url)).toContain("é\r\n\r\n[…]");
  });
});

describe("buildIcs", () => {
  it("writes an importable event with escaped and folded text", () => {
    const parsed = parseEventDraft({
      title: "Follow-up; pricing, v2",
      start: "2026-12-03T15:00:00Z",
      durationMinutes: 45,
      description: `Agenda:\n${"x".repeat(100)}`,
      attendees: ["ana@example.com"],
    });
    if (!("event" in parsed)) throw new Error(parsed.error);
    const ics = buildIcs(parsed.event, {
      now: new Date("2026-11-30T10:00:00Z"),
      uid: "abc",
    });
    const lines = ics.split("\r\n");

    expect(lines).toContain("DTSTART:20261203T150000Z");
    expect(lines).toContain("DTEND:20261203T154500Z");
    expect(lines).toContain("SUMMARY:Follow-up\\; pricing\\, v2");
    expect(lines).toContain("ATTENDEE;RSVP=TRUE:mailto:ana@example.com");
    expect(lines.every((line) => line.length <= 75)).toBe(true);
    expect(ics.replace(/\r\n /g, "")).toContain(
      `DESCRIPTION:Agenda:\\n${"x".repeat(100)}`,
    );
    expect(
      parseEventDraft({ title: "x", start: "next Tuesday" }),
    ).toHaveProperty("error");
  });
});
