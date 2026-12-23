import { beforeEach, describe, expect, it, vi } from "vitest";

import { sendAgentPrivacy } from "./agent-privacy";

const serverRequest = vi.hoisted(() => vi.fn());
vi.mock("./api", () => ({ serverRequest }));

const DEFAULT = '["cards","documents","secrets"]';

describe("telling servers what to hide from agents", () => {
  let kept: Map<string, string>;
  const storage = {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  };
  beforeEach(() => {
    kept = new Map();
    serverRequest.mockReset().mockResolvedValue(null);
  });

  it("sends a choice once, and a return to the default too", async () => {
    await sendAgentPrivacy(["a"], DEFAULT, storage);
    expect(serverRequest).not.toHaveBeenCalled();

    await sendAgentPrivacy(["a"], '["emails"]', storage);
    await sendAgentPrivacy(["a"], '["emails"]', storage);
    expect(serverRequest.mock.calls).toEqual([
      ["a", "PUT", "/v1/mcp/privacy", { hide: ["emails"] }],
    ]);

    await sendAgentPrivacy(["a"], DEFAULT, storage);
    expect(serverRequest).toHaveBeenCalledTimes(2);
  });

  it("tries a server that was away again, and not the others", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    serverRequest.mockImplementation(async (id: string) => {
      if (id === "away") throw new Error("offline");
    });
    expect(await sendAgentPrivacy(["a", "away"], "[]", storage)).toBe(false);
    serverRequest.mockReset().mockResolvedValue(null);
    expect(await sendAgentPrivacy(["a", "away"], "[]", storage)).toBe(true);
    expect(serverRequest.mock.calls.map(([id]) => id)).toEqual(["away"]);
  });
});
