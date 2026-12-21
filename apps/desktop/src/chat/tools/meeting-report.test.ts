import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  listMeetings: vi.fn(),
  getMeeting: vi.fn(),
}));

vi.mock("@anlg/plugin-db", () => mocks);

import { reviewMeetings } from "./meeting-report";

function item(id: string, started_at: string) {
  return { id, title: id, started_at, created_at: started_at };
}

function meeting(id: string, started_at: string, people: string[] = []) {
  return {
    id,
    title: `Meeting ${id}`,
    started_at,
    created_at: started_at,
    folder_path: null,
    note: { markdown: "Raw notes" },
    summaries: [{ markdown: `## Decisions\nShip ${id}` }],
    participants: people.map((name, index) => ({
      human_id: `h${index}`,
      display_name: name,
      email: `${name.toLowerCase()}@example.com`,
    })),
    action_items: [
      {
        text: `Follow up on ${id}`,
        assignee_human_id: "h0",
        status: "open",
        due_at: "",
      },
    ],
    highlights: [{ text: "Budget", comment: "check numbers" }],
  };
}

describe("reviewMeetings", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listMeetings.mockResolvedValue({
      meetings: [
        item("m4", "2026-12-20T10:00:00Z"),
        item("m3", "2026-12-10T10:00:00Z"),
        item("m2", "2026-12-01T10:00:00Z"),
        item("m1", "2026-11-01T10:00:00Z"),
      ],
      pagination: {},
    });
    mocks.getMeeting.mockImplementation(async ({ meeting_id }) =>
      meeting(
        meeting_id,
        `2026-12-${meeting_id === "m4" ? 20 : 10}T10:00:00Z`,
        meeting_id === "m3" ? ["Ana", "Bruno"] : ["Carla"],
      ),
    );
  });

  it("opens only the meetings in range and gives each one's report material", async () => {
    const result = await reviewMeetings({
      from: "2026-12-02",
      to: "2026-12-20",
    });

    expect(mocks.getMeeting.mock.calls.map(([input]) => input)).toEqual([
      { meeting_id: "m4" },
      { meeting_id: "m3" },
    ]);
    expect(result.more).toBe(false);
    expect(result.meetings[1]).toEqual({
      meeting_id: "m3",
      title: "Meeting m3",
      date: "2026-12-10",
      folder_path: null,
      participants: ["Ana", "Bruno"],
      summary: "## Decisions\nShip m3",
      action_items: [
        {
          text: "Follow up on m3",
          assignee: "Ana",
          status: "open",
          due_at: null,
        },
      ],
      highlights: ["Budget — check numbers"],
    });
  });

  it("filters by participant and says when more meetings match than the limit", async () => {
    const byPerson = await reviewMeetings({ person: "bruno" });
    expect(byPerson.meetings.map((entry) => entry.meeting_id)).toEqual(["m3"]);

    const limited = await reviewMeetings({ limit: 2 });
    expect(limited.meetings).toHaveLength(2);
    expect(limited.more).toBe(true);
    expect(limited.message).toMatch(/More meetings match/);

    const chosen = await reviewMeetings({ meeting_ids: ["m1"] });
    expect(chosen.meetings.map((entry) => entry.meeting_id)).toEqual(["m1"]);
  });
});
