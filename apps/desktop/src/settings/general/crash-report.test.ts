import { describe, expect, test } from "vitest";

import {
  buildCrashReport,
  prepareTerms,
  scrubText,
  selectLogLines,
  trimForIssue,
} from "./crash-report";

describe("scrubText", () => {
  test("removes paths, emails, links, secrets and addresses", () => {
    const line =
      "ERROR failed to open /Users/ana.souza/Documents/Client/call.wav for ana@example.com at https://api.example.com/v1/x?key=1 with sk-abcdefghijklmnop1234 from 192.168.0.12 Authorization: Bearer abc.def";
    const scrubbed = scrubText(line, []);
    expect(scrubbed).toBe(
      "ERROR failed to open [path].wav for [email] at https://api.example.com/[…] with [secret] from [ip] Authorization: [secret] [secret]",
    );
  });

  test("removes Windows and Linux home paths", () => {
    expect(
      scrubText("C:\\Users\\Ana\\AppData\\x.log /home/ana/.config", []),
    ).toBe("[path].log [path].config");
  });

  test("replaces known titles and names, longest first, by whole word", () => {
    const terms = prepareTerms([
      { value: "Acme budget review", kind: "title" },
      { value: "Ana Souza", kind: "name" },
      { value: "Acme", kind: "organization" },
    ]);
    expect(
      scrubText(
        "WARN summary of Acme budget review by Ana Souza; Ana met Acme. Banana stays.",
        terms,
      ),
    ).toBe(
      "WARN summary of [title] by [name]; [name] met [organization]. Banana stays.",
    );
  });

  test("blanks quoted title fields", () => {
    expect(scrubText('INFO saved title="Weekly sync" id=3', [])).toBe(
      'INFO saved title="[text]" id=3',
    );
  });
});

describe("report", () => {
  test("keeps problems and the recent tail", () => {
    const log = ["INFO a", "ERROR b", "INFO c", "INFO d"].join("\n");
    expect(selectLogLines(log, 1)).toEqual(["ERROR b", "INFO d"]);
  });

  test("starts with the device and scrubs every line", () => {
    const report = buildCrashReport({
      device: { appVersion: "0.19.0", osVersion: "14.5", arch: "aarch64" },
      log: "ERROR mail me at a@b.co",
      terms: [],
    });
    expect(report).toBe(
      "Librelog 0.19.0, OS 14.5, aarch64\n\nERROR mail me at [email]",
    );
  });

  test("trims the oldest lines to fit an issue URL", () => {
    const report = ["header", "old line", "new line"].join("\n");
    expect(trimForIssue(report, 20)).toBe("header\n[…]\nnew line");
  });
});
