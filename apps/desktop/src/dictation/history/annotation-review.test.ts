import { describe, expect, it } from "vitest";

import { mergeReview } from "./annotation-review";

type Local = NonNullable<Parameters<typeof mergeReview>[0]>;
type Remote = NonNullable<Parameters<typeof mergeReview>[1]>;

const local = {
  resolved: false,
  resolved_by: null,
  replies: [
    {
      id: "l1",
      author_name: "Me",
      agent: false,
      body: "Please fix",
      link: null,
      created_at: new Date(1_000).toISOString(),
    },
  ],
} as unknown as Local;

const remote = {
  status: "resolved",
  resolvedBy: "Claude",
  replies: [
    {
      id: "r2",
      authorName: "Claude",
      agent: true,
      body: "Fixed",
      link: "https://example.com/pr/1",
      createdAt: 2_000,
    },
    {
      id: "r1",
      authorName: "Me",
      agent: false,
      body: "Please fix",
      link: null,
      createdAt: 1_001,
    },
  ],
} as unknown as Remote;

describe("mergeReview", () => {
  it("shows one conversation, with the person's reply once", () => {
    const review = mergeReview(local, remote);
    expect(review.replies.map((reply) => reply.id)).toEqual(["l1", "r2"]);
    expect(review).toMatchObject({ resolved: true, resolvedBy: "Claude" });
  });

  it("is open and empty when nobody answered", () => {
    expect(mergeReview(null, null)).toEqual({
      resolved: false,
      resolvedBy: null,
      replies: [],
    });
  });
});
