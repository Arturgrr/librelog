import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ openNew: vi.fn() }));

const lingui = vi.hoisted(() => {
  const t = (
    input: TemplateStringsArray | { message?: string } | string,
    ...values: unknown[]
  ) => {
    if (Array.isArray(input)) {
      return input.reduce(
        (message, part, index) =>
          `${message}${part}${index < values.length ? String(values[index]) : ""}`,
        "",
      );
    }

    if (typeof input === "string") {
      return input;
    }

    if ("message" in input) {
      return input.message ?? "";
    }

    return "";
  };

  return { t };
});

vi.mock("@lingui/react/macro", () => ({
  Trans: ({
    children,
    id,
    message,
  }: {
    children?: ReactNode;
    id?: string;
    message?: string;
  }) => <>{children ?? message ?? id}</>,
  useLingui: () => ({
    _: lingui.t,
    t: lingui.t,
  }),
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));

vi.mock("~/annotate/system", () => ({
  annotateAvailable: () => false,
  annotateSupported: () => false,
}));

vi.mock("~/capture/system", () => ({
  captureAvailable: () => true,
  captureOnLinux: () => false,
}));

vi.mock("~/store/zustand/tabs", async (original) => {
  const state = {
    currentTab: { type: "settings", state: { tab: "app" } },
    openNew: mocks.openNew,
  };
  return {
    ...(await original<typeof import("~/store/zustand/tabs")>()),
    useTabs: Object.assign(
      (selector: (value: typeof state) => unknown) => selector(state),
      { getState: () => state },
    ),
  };
});

import { SettingsNav } from "./settings";

import { useSettingTarget } from "~/settings/links";

describe("SettingsNav", () => {
  afterEach(cleanup);

  beforeEach(() => mocks.openNew.mockClear());

  it.each([
    ["Privacy and permissions", "privacy"],
    ["Dictation", "dictation"],
    ["Captures", "capture"],
  ])("opens %s", (label, tab) => {
    render(<SettingsNav />);
    fireEvent.click(screen.getByRole("button", { name: label }));
    expect(mocks.openNew).toHaveBeenCalledWith({
      type: "settings",
      state: { tab, section: null },
    });
  });

  it("filters nav items by item or group label", () => {
    render(<SettingsNav />);
    const input = screen.getByPlaceholderText("Search settings...");

    fireEvent.change(input, { target: { value: "appear" } });
    expect(screen.getByText("Appearance")).toBeTruthy();
    expect(screen.queryByText("Dictation")).toBeNull();

    fireEvent.change(input, { target: { value: "models" } });
    expect(screen.getByRole("button", { name: "Transcription" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Intelligence" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Appearance" })).toBeNull();
  });

  it("finds a setting by its keywords and opens its page on that setting", () => {
    render(<SettingsNav />);

    fireEvent.change(screen.getByPlaceholderText("Search settings..."), {
      target: { value: "ZOOM" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Interface size/ }));

    expect(mocks.openNew).toHaveBeenCalledWith({
      type: "settings",
      state: { tab: "appearance", section: null },
    });
    expect(useSettingTarget.getState().target).toBe("interface-size");
  });

  it("shows an empty state when no settings match", () => {
    render(<SettingsNav />);

    fireEvent.change(screen.getByPlaceholderText("Search settings..."), {
      target: { value: "zzzzzz" },
    });

    expect(screen.getByText("No results found.")).toBeTruthy();
  });

  it.each([
    [
      "the clear button",
      () => {
        fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
      },
    ],
    [
      "Escape",
      () => {
        fireEvent.keyDown(screen.getByPlaceholderText("Search settings..."), {
          key: "Escape",
        });
      },
    ],
  ])("restores the full list when search is cleared with %s", (_, clear) => {
    render(<SettingsNav />);

    fireEvent.change(screen.getByPlaceholderText("Search settings..."), {
      target: { value: "audio" },
    });
    expect(screen.queryByText("Appearance")).toBeNull();

    clear();

    expect(screen.getByText("Appearance")).toBeTruthy();
  });
});
