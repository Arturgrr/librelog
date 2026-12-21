import { describe, expect, it } from "vitest";

import { proxyOptionFor, withNetworkProxy } from "./network-proxy";

const direct = { all: { url: "http://127.0.0.1:9", noProxy: "*" } };

describe("proxyOptionFor", () => {
  it.each([
    "http://localhost:11434/api/tags",
    "http://127.0.0.1:1234/v1/models",
    "http://[::1]:8080/v1",
  ])("never sends %s through a proxy", (url) => {
    for (const mode of ["system", "custom", "direct"] as const) {
      expect(
        proxyOptionFor(new URL(url), { mode, url: "http://proxy:3128" }),
      ).toEqual(direct);
    }
  });

  it("follows the setting for other hosts", () => {
    const url = new URL("https://api.openai.com/v1/models");
    expect(proxyOptionFor(url, { mode: "system", url: "" })).toBeUndefined();
    expect(proxyOptionFor(url, { mode: "direct", url: "" })).toEqual(direct);
    expect(
      proxyOptionFor(url, { mode: "custom", url: "http://proxy:3128" }),
    ).toEqual({
      all: { url: "http://proxy:3128", noProxy: "localhost,127.0.0.1,::1" },
    });
    // A custom choice with no address yet keeps the system's proxy.
    expect(proxyOptionFor(url, { mode: "custom", url: "" })).toBeUndefined();
  });
});

describe("withNetworkProxy", () => {
  it("leaves a request that needs nothing unchanged", () => {
    const init = { method: "GET" };
    expect(withNetworkProxy("https://example.com", init)).toBe(init);
  });

  it("adds the direct option for a local server without changing the rest", () => {
    const init = { method: "POST", body: "{}" };
    expect(withNetworkProxy("http://localhost:11434/api/chat", init)).toEqual({
      ...init,
      proxy: direct,
    });
  });
});
