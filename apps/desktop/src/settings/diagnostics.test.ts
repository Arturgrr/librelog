import { describe, expect, it, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));
vi.mock("~/settings/ai/stt/health", () => ({ useConnectionHealth: vi.fn() }));

import type { SttDevice } from "@anlg/plugin-local-stt";

import { pickGpu } from "./diagnostics";

const device = (id: string, kind: "gpu" | "cpu", failed = false) =>
  ({ id, name: id, kind, backend: "vulkan", failed }) as SttDevice;

describe("pickGpu", () => {
  it("reports a working GPU before one that failed, and none for the processor alone", () => {
    expect(
      pickGpu([device("broken", "gpu", true), device("ok", "gpu")]),
    ).toEqual({ gpu: device("ok", "gpu"), failed: false });
    expect(pickGpu([device("broken", "gpu", true)])?.failed).toBe(true);
    expect(pickGpu([device("cpu", "cpu")])).toBe(null);
  });
});
