import { describe, expect, it, vi } from "vitest";

const queries = vi.hoisted(() => ({
  getStoredSettingValues: vi.fn(),
  setSettingValue: vi.fn(),
}));

vi.mock("~/settings/queries", () => queries);

import { buildChangeSettingTool, usePendingSettingChanges } from "./settings";

const change = (toolCallId: string, input: object) =>
  buildChangeSettingTool().execute!(
    input as never,
    {
      toolCallId,
    } as never,
  ) as unknown as Promise<{ status: string; message?: string }>;

describe("change_setting", () => {
  queries.getStoredSettingValues.mockResolvedValue({
    values: {},
    hasValues: new Set(),
  });

  it("changes a setting only once the person confirms", async () => {
    const applied = change("a", { key: "auto_summary", value: false });
    await vi.waitFor(() =>
      expect(usePendingSettingChanges.getState().changes.has("a")).toBe(true),
    );
    expect(queries.setSettingValue).not.toHaveBeenCalled();
    usePendingSettingChanges.getState().resolve("a", true);
    expect(await applied).toMatchObject({ status: "applied" });
    expect(queries.setSettingValue).toHaveBeenCalledWith("auto_summary", false);

    const declined = change("b", { key: "theme", value: "dark" });
    await vi.waitFor(() =>
      expect(usePendingSettingChanges.getState().changes.has("b")).toBe(true),
    );
    usePendingSettingChanges.getState().resolve("b", false);
    expect(await declined).toMatchObject({ status: "declined" });
    expect(queries.setSettingValue).toHaveBeenCalledTimes(1);
  });

  it("refuses settings outside the list without asking", async () => {
    expect(
      await change("c", { key: "hook_after_meeting", value: "rm -rf ~" }),
    ).toMatchObject({ status: "error" });
    expect(usePendingSettingChanges.getState().changes.size).toBe(0);
  });
});
