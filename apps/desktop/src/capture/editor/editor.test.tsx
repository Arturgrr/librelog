import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CaptureEditor } from "./index";

const image = { width: 1600, height: 1000 } as ImageBitmap;

function setup(props: { closeAfterCopy?: boolean } = {}) {
  const onClose = vi.fn();
  const onCopy = vi.fn(() => Promise.resolve());
  const resolved = () => Promise.resolve();
  render(
    <CaptureEditor
      image={image}
      scale={2}
      onCopy={onCopy}
      onSave={resolved}
      onSaveAs={resolved}
      onOpen={resolved}
      onClose={onClose}
      {...props}
    />,
  );
  const canvas = screen.getByTestId("capture-canvas");
  const drawRectangle = () => {
    fireEvent.keyDown(window, { key: "r" });
    fireEvent.pointerDown(canvas, { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(canvas, { clientX: 30, clientY: 30, pointerId: 1 });
    fireEvent.pointerUp(canvas, { clientX: 30, clientY: 30, pointerId: 1 });
  };
  return { onClose, onCopy, drawRectangle };
}

vi.mock("./flatten", () => ({ flatten: async () => new Blob(["png"]) }));

describe("CaptureEditor", () => {
  afterEach(cleanup);
  beforeEach(() => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  });

  it("undoing the only drawn mark leaves nothing to discard on close", () => {
    const { onClose, drawRectangle } = setup();
    drawRectangle();
    expect(screen.getByRole("button", { name: "Undo" })).not.toHaveProperty(
      "disabled",
      true,
    );
    fireEvent.keyDown(window, { key: "z", metaKey: true });
    expect(screen.getByRole("button", { name: "Undo" })).toHaveProperty(
      "disabled",
      true,
    );
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("closes after a copy, which says when it holds marks no file has", async () => {
    const { onClose, onCopy, drawRectangle } = setup({ closeAfterCopy: true });
    drawRectangle();
    fireEvent.keyDown(window, { key: "c", metaKey: true });
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(onCopy).toHaveBeenCalledWith(expect.anything(), true);
  });

  it("stays open when copying failed, with the marks still unsaved", async () => {
    const { onClose, onCopy, drawRectangle } = setup({ closeAfterCopy: true });
    onCopy.mockRejectedValue(new Error("No clipboard"));
    drawRectangle();
    fireEvent.keyDown(window, { key: "c", metaKey: true });
    await screen.findByText("No clipboard");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("asks before closing with unsaved changes", () => {
    const { onClose, drawRectangle } = setup();
    drawRectangle();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(onClose).toHaveBeenCalledOnce();
  });
});
