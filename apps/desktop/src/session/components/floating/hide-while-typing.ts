import { type RefObject, useEffect, useState } from "react";

const PAUSE_MS = 1_500;

/**
 * Whether the note's floating controls should be out of the way: from the
 * first key typed in the note until a pause or a movement of the mouse.
 */
export function useHiddenWhileTyping(ref: RefObject<HTMLElement | null>) {
  const [hidden, setHidden] = useState(false);

  useEffect(() => {
    const panel = ref.current?.closest("[data-chat-floating-anchor]");
    if (!panel) return;

    let timer: ReturnType<typeof setTimeout> | undefined;
    let pointer: { x: number; y: number } | null = null;
    const show = () => {
      clearTimeout(timer);
      pointer = null;
      setHidden(false);
    };
    const onType = (event: Event) => {
      const target = event.target;
      if (
        !(target instanceof HTMLElement) ||
        !target.closest("[data-session-surface]") ||
        !target.closest("[contenteditable='true']") ||
        (event instanceof KeyboardEvent && !changesText(event))
      ) {
        return;
      }
      clearTimeout(timer);
      timer = setTimeout(show, PAUSE_MS);
      setHidden(true);
    };
    // Text scrolling under a still pointer also fires move events.
    const onPointerMove = (event: Event) => {
      const { screenX: x, screenY: y } = event as PointerEvent;
      if (pointer && (pointer.x !== x || pointer.y !== y)) show();
      pointer = { x, y };
    };

    panel.addEventListener("keydown", onType, true);
    panel.addEventListener("input", onType, true);
    panel.addEventListener("pointermove", onPointerMove);
    panel.addEventListener("pointerdown", show);
    return () => {
      clearTimeout(timer);
      panel.removeEventListener("keydown", onType, true);
      panel.removeEventListener("input", onType, true);
      panel.removeEventListener("pointermove", onPointerMove);
      panel.removeEventListener("pointerdown", show);
    };
  }, [ref]);

  return hidden;
}

function changesText(event: KeyboardEvent): boolean {
  if (event.metaKey || (event.ctrlKey && !event.altKey)) return false;
  return (
    event.key.length === 1 ||
    ["Enter", "Backspace", "Delete", "Process"].includes(event.key)
  );
}
