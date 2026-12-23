import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

vi.mock("~/sidebar", () => ({ LeftSidebar: () => <p>List</p> }));

import { ListPanel } from "./list-panel";
import { DEFAULT_LIST_WIDTH_PX, useListPanel } from "./list-panel-store";

beforeEach(() => {
  Element.prototype.setPointerCapture = vi.fn();
  useListPanel.setState({ width: DEFAULT_LIST_WIDTH_PX, closed: false });
});
afterEach(cleanup);

function drag(by: number) {
  const edge = screen.getByRole("separator", { name: "Resize list" });
  fireEvent.pointerDown(edge, { button: 0, clientX: 500, pointerId: 1 });
  fireEvent.pointerMove(edge, { clientX: 500 + by, pointerId: 1 });
  fireEvent.pointerUp(edge, { clientX: 500 + by, pointerId: 1 });
}

it("keeps the dragged width within its limits, and closes when dragged far in", () => {
  render(<ListPanel detailOpen={false} />);
  drag(40);
  expect(useListPanel.getState().width).toBe(DEFAULT_LIST_WIDTH_PX + 40);
  drag(900);
  expect(useListPanel.getState().width).toBe(360);
  drag(-330);
  expect(useListPanel.getState()).toMatchObject({ width: 360, closed: true });
  expect(screen.queryByText("List")).toBeNull();
});
