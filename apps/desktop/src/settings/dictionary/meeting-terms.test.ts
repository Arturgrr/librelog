import { describe, expect, it } from "vitest";

import { groundedMeetingTerms } from "./meeting-terms";

describe("groundedMeetingTerms", () => {
  it("keeps only terms and spellings the transcript backs, and only new spellings for listed terms", () => {
    const transcript =
      "Ask Arthur GR about the super base migration and the Kubernetes rollout with Supabase.";
    expect(
      groundedMeetingTerms(
        [
          { term: "Arturgrr", soundsLike: ["arthur gr", "artur"] },
          { term: "Supabase", soundsLike: ["super base", "supa base"] },
          { term: "Kubernetes", soundsLike: [] },
          { term: "Zanzibar", soundsLike: ["zanzi bar"] },
          { term: "Helm", soundsLike: [] },
          { term: "rollout", soundsLike: [] },
        ],
        transcript,
        [{ term: "supabase", soundsLike: ["supa base"] }],
        ["Rollout"],
      ),
    ).toEqual([
      { term: "Arturgrr", soundsLike: ["arthur gr"], listed: false },
      { term: "supabase", soundsLike: ["super base"], listed: true },
      { term: "Kubernetes", soundsLike: [], listed: false },
    ]);
  });
});
