import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { TimelineDateRail } from "./date-rail";

afterEach(cleanup);

describe("TimelineDateRail", () => {
  it("jumps a day, a week or a month from the keyboard", () => {
    const container = document.createElement("div");
    const scrolled: string[] = [];
    const days = ["2026-12-20", "2026-12-18", "2026-12-10", "2026-11-05"];
    for (const day of days) {
      const node = document.createElement("div");
      node.setAttribute("data-sidebar-timeline-session-id", day);
      node.scrollIntoView = vi.fn(() => scrolled.push(day));
      container.append(node);
    }
    const ref = createRef<HTMLDivElement>();
    (ref as { current: HTMLDivElement | null }).current = container;

    render(
      <TimelineDateRail
        entries={days.map((day) => ({
          id: day,
          title: day,
          time: new Date(`${day}T12:00:00Z`),
        }))}
        timezone="UTC"
        scrollContainerRef={ref}
        topClassName="top-0"
      />,
    );
    const rail = screen.getByRole("slider");

    fireEvent.keyDown(rail, { key: "ArrowDown" });
    fireEvent.keyDown(rail, { key: "PageDown" });
    fireEvent.keyDown(rail, { key: "PageUp", shiftKey: true });

    expect(scrolled).toEqual(["2026-12-18", "2026-12-10", "2026-12-20"]);
    expect(rail.getAttribute("aria-valuenow")).toBe("0");
  });
});
