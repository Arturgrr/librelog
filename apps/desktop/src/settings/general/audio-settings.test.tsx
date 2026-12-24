import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { AudioDeviceRow } from "./audio-settings";

afterEach(cleanup);

it("shows when the selected microphone is unavailable and will fall back", () => {
  render(
    <AudioDeviceRow
      title="Microphone"
      description=""
      value="Disconnected Microphone"
      devices={["External Microphone"]}
      onChange={vi.fn()}
    />,
  );
  expect(
    screen.getByRole("combobox", { name: "Microphone" }).textContent,
  ).toContain("Disconnected Microphone (Unavailable — using current default)");
});
