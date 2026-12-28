import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";

import {
  afterRepairFailure,
  meetingOutcome,
  planAfterStop,
} from "./after-stop-test-core";

// The tests of a stopped meeting prove nothing about the app unless their
// stand-in decides what the Rust core does.
test("the stand-in decides as crates/meeting-runtime does", () => {
  const vectors = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../../crates/meeting-runtime/tests/vectors.jsonl",
    ),
    "utf8",
  );
  for (const line of vectors.trim().split(/\r?\n/u)) {
    const { plan, outcome, failure, output } = JSON.parse(line);
    const decided = plan
      ? planAfterStop(plan)
      : outcome
        ? meetingOutcome(outcome)
        : afterRepairFailure(failure);
    expect(decided, line).toEqual(output);
  }
});
