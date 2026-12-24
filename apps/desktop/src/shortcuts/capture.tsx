import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import {
  DOUBLE_TAP_PREFIX,
  modifierChord,
  ShortcutKeys,
  shortcutKeys,
} from "./keys";

import { waitForAnnotateCleanup } from "~/annotate/registration";
import { waitForCaptureCleanup } from "~/capture/registration";
import { waitForDictationCleanup } from "~/dictation/lifecycle";
import { waitForPasteLastCleanup } from "~/dictation/paste-last";
import { waitForDictationPresetCleanup } from "~/dictation/preset-switch";
import { waitForTypedTextCleanup } from "~/dictation/typed-text";
import { waitForMeetingShortcutCleanup } from "~/stt/meeting-shortcut";

const DOUBLE_TAP_CODES = [
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
  "ControlLeft",
  "ControlRight",
  "ShiftLeft",
  "ShiftRight",
];
const MODIFIER_KEYS = ["Control", "Alt", "Meta", "Shift", "Fn"];
// The middle, back and forward buttons, by `MouseEvent.button`.
const MOUSE_BUTTONS: Record<number, string> = {
  1: "Mouse3",
  3: "Mouse4",
  4: "Mouse5",
};

function heldModifiers(event: KeyboardEvent | PointerEvent) {
  return [
    event.ctrlKey && "Control",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Super",
  ].filter((modifier): modifier is string => Boolean(modifier));
}

// How long modifiers let go alone wait for a second tap to make it a double
// one.
const DOUBLE_TAP_MS = 500;

/**
 * Reads the next shortcut pressed and hands it over at once. Keys are read on
 * the window: WebKit does not focus a button when it is clicked, so the button
 * would never receive them. With `chords`, modifiers released with nothing
 * else and the middle and side mouse buttons are shortcuts too.
 */
export function ShortcutCapture({
  label,
  doubleTap,
  chords = false,
  tab = false,
  busy,
  children,
  onInput,
  onConfirm,
  onCancel,
}: {
  label: string;
  doubleTap: boolean;
  chords?: boolean;
  /** Tab alone is a key like the others instead of leaving the capture. */
  tab?: boolean;
  busy: boolean;
  children?: React.ReactNode;
  onInput: () => void;
  onConfirm: (shortcut: string) => void;
  onCancel: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // Wait until the registered shortcuts are released, or pressing one would
  // start dictation or paste instead of reaching this page.
  const prepare = useMutation({
    mutationFn: () =>
      Promise.all([
        waitForDictationCleanup(),
        waitForPasteLastCleanup(),
        waitForDictationPresetCleanup(),
        waitForTypedTextCleanup(),
        waitForMeetingShortcutCleanup(),
        waitForAnnotateCleanup(),
        waitForCaptureCleanup(),
      ]),
  });
  const [capture, setCapture] = useState<{
    pending: string | null;
    held: string[];
  }>({ pending: null, held: [] });
  const latest = useRef({
    capture,
    ready: prepare.isSuccess,
    busy,
    onInput,
    onConfirm,
    onCancel,
  });
  latest.current = {
    capture,
    ready: prepare.isSuccess,
    busy,
    onInput,
    onConfirm,
    onCancel,
  };

  useMountEffect(() => {
    prepare.mutate();
    let lastModifier: { code: string; at: number } | null = null;
    // The modifier keys down now, the most held together since none was,
    // and whether only modifiers were pressed meanwhile.
    const down = new Set<string>();
    let most: string[] = [];
    let alone = false;
    let waiting: ReturnType<typeof setTimeout> | undefined;
    const confirm = (shortcut: string) => {
      update({ pending: shortcut, held: [] });
      latest.current.onConfirm(shortcut);
    };
    const modifierCode = (event: KeyboardEvent) =>
      event.key === "Fn" ? "Fn" : event.code;
    const update = (next: Partial<typeof capture>) => {
      latest.current.capture = { ...latest.current.capture, ...next };
      setCapture(latest.current.capture);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      const { ready, busy, onInput, onCancel } = latest.current;
      const modifiers = heldModifiers(event);
      if (!tab && event.key === "Tab" && modifiers.length === 0)
        return onCancel();
      // Keep app hotkeys, and the page's Escape handling, out of the capture.
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") return onCancel();
      if (!ready || busy || event.repeat) return;
      clearTimeout(waiting);
      onInput();
      if (MODIFIER_KEYS.includes(event.key)) {
        if (down.size === 0) {
          alone = true;
          most = [];
        }
        down.add(modifierCode(event));
        if (down.size > most.length) most = [...down];
        // Where double taps are allowed (macOS dictation), two quick presses of
        // one modifier key on its own record a double-tap shortcut.
        const previous = lastModifier;
        lastModifier =
          doubleTap &&
          modifiers.length === 1 &&
          DOUBLE_TAP_CODES.includes(event.code)
            ? { code: event.code, at: performance.now() }
            : null;
        if (
          lastModifier &&
          previous?.code === event.code &&
          lastModifier.at - previous.at < DOUBLE_TAP_MS
        ) {
          lastModifier = null;
          alone = false;
          return confirm(`${DOUBLE_TAP_PREFIX}${event.code}`);
        }
        return update({ held: modifiers });
      }
      lastModifier = null;
      alone = false;
      confirm([...modifiers, event.code].join("+"));
    };
    const onKeyUp = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (MODIFIER_KEYS.includes(event.key)) {
        down.delete(modifierCode(event));
        const { ready, busy } = latest.current;
        if (chords && alone && down.size === 0 && ready && !busy) {
          alone = false;
          const chord = modifierChord(most);
          update({ pending: chord, held: [] });
          waiting = setTimeout(
            () => confirm(chord),
            doubleTap && most.length === 1 ? DOUBLE_TAP_MS : 0,
          );
          return;
        }
      }
      if (latest.current.capture.held.length > 0)
        update({ held: heldModifiers(event) });
    };
    const onPointerDown = (event: PointerEvent) => {
      const button = MOUSE_BUTTONS[event.button];
      if (chords && button) {
        event.preventDefault();
        event.stopPropagation();
        const { ready, busy, onInput } = latest.current;
        if (!ready || busy) return;
        onInput();
        lastModifier = null;
        alone = false;
        return confirm([...heldModifiers(event), button].join("+"));
      }
      const target = event.target as Element;
      if (
        !ref.current?.contains(target) &&
        !target.closest("[data-shortcut-presets]")
      )
        latest.current.onCancel();
    };
    // The back and forward buttons would otherwise go back in Settings.
    const onPointerUp = (event: PointerEvent) => {
      if (chords && MOUSE_BUTTONS[event.button]) event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("pointerup", onPointerUp, true);
    return () => {
      clearTimeout(waiting);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("pointerup", onPointerUp, true);
    };
  });

  const keys =
    capture.held.length > 0
      ? capture.held
      : capture.pending && shortcutKeys(capture.pending);

  return (
    <div
      ref={ref}
      className={cn([
        "bg-card outline-ring inline-flex h-7 items-center rounded-md outline-1",
      ])}
    >
      <div
        role="textbox"
        aria-label={label}
        aria-busy={busy || !prepare.isSuccess}
        className="flex h-7 items-center px-2 text-xs"
      >
        {!prepare.isSuccess ? (
          <Trans>Preparing…</Trans>
        ) : keys ? (
          <ShortcutKeys keys={keys} />
        ) : (
          <span className="text-muted-foreground">
            <Trans>Press the shortcut…</Trans>
          </span>
        )}
      </div>
      {children}
    </div>
  );
}
