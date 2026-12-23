import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { useId, useRef, useState } from "react";

import {
  commands as shortcutCommands,
  type DictationShortcut,
} from "@anlg/plugin-shortcut";
import { Plus, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { waitForAnnotateCleanup } from "~/annotate/registration";
import { useAnnotateShortcuts } from "~/annotate/system";
import { waitForCaptureCleanup } from "~/capture/registration";
import { useCaptureShortcuts } from "~/capture/system";
import { waitForDictationCleanup } from "~/dictation/lifecycle";
import { waitForPasteLastCleanup } from "~/dictation/paste-last";
import { waitForDictationPresetCleanup } from "~/dictation/preset-switch";
import { useDictationPresetShortcut } from "~/dictation/presets";
import {
  MAX_DICTATION_SHORTCUTS,
  persistDictationShortcuts,
  useActionShortcutKeys,
  useExtraDictationShortcuts,
} from "~/dictation/shortcut-modes";
import { useDictationStatus } from "~/dictation/state";
import { waitForTypedTextCleanup } from "~/dictation/typed-text";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { ShortcutModeSelect } from "~/settings/dictation-shortcut-modes";
import { SecureInputNotice } from "~/settings/secure-input-notice";
import { useConfigValue } from "~/shared/config";
import { waitForMeetingShortcutCleanup } from "~/stt/meeting-shortcut";

const DOUBLE_TAP_PREFIX = "DoubleTap+";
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
const MODIFIER_ALIASES: Record<string, string> = {
  ctrl: "control",
  option: "alt",
  meta: "super",
  command: "super",
  cmd: "super",
};
// Each modifier's name for either side, then its left and right keys.
const MODIFIER_SIDES = [
  ["Control", "ControlLeft", "ControlRight"],
  ["Alt", "AltLeft", "AltRight"],
  ["Shift", "ShiftLeft", "ShiftRight"],
  ["Super", "MetaLeft", "MetaRight"],
] as const;
const MODIFIER_TOKENS = new Set([
  "fn",
  ...MODIFIER_SIDES.flat().map((token) => token.toLowerCase()),
]);
// The middle, back and forward buttons, by `MouseEvent.button`.
const MOUSE_BUTTONS: Record<number, string> = {
  1: "Mouse3",
  3: "Mouse4",
  4: "Mouse5",
};

export function isDoubleTapShortcut(shortcut: string) {
  return shortcut.startsWith(DOUBLE_TAP_PREFIX);
}

export function shortcutKeys(shortcut: string) {
  return isDoubleTapShortcut(shortcut)
    ? [shortcut.slice(DOUBLE_TAP_PREFIX.length), "DoubleTap"]
    : shortcut.split("+");
}

// Shortcuts that differ only in the order or spelling of their modifiers are
// the same shortcut.
export function shortcutIdentity(shortcut: string) {
  if (isDoubleTapShortcut(shortcut)) return shortcut;
  const parts = shortcut
    .toLowerCase()
    .split("+")
    .map((part) => MODIFIER_ALIASES[part] ?? part);
  const last = parts[parts.length - 1];
  const key = last && !MODIFIER_TOKENS.has(last) ? parts.pop() : undefined;
  return [...[...new Set(parts)].sort(), ...(key ? [key] : [])].join("+");
}

// The modifier keys held together and released with nothing else, as a
// shortcut: one key keeps its side, a modifier held on both sides keeps
// both, and any other modifier of several is either side, so ⌥⌘ works from
// either hand.
export function modifierChord(codes: string[]) {
  const held = [...new Set(codes)];
  if (held.length === 1) return held[0];
  const parts = MODIFIER_SIDES.flatMap(([either, left, right]) => {
    const sides = [left, right].filter((code) => held.includes(code));
    if (sides.length === 2) return sides;
    return sides.length === 1 ? [either] : [];
  });
  return [...parts, ...(held.includes("Fn") ? ["Fn"] : [])].join("+");
}

// A shortcut of one modifier alone, by its sides: the side picker swaps it.
function lonelyModifier(shortcut: string) {
  return MODIFIER_SIDES.find((sides) =>
    (sides as readonly string[]).includes(shortcut),
  );
}

function heldModifiers(event: KeyboardEvent | PointerEvent) {
  return [
    event.ctrlKey && "Control",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Super",
  ].filter((modifier): modifier is string => Boolean(modifier));
}

export function useKeyLabel() {
  const { t } = useLingui();
  const mac = platform() === "macos";
  const labels: Record<string, string> = {
    Control: mac ? "⌃" : "Ctrl",
    Alt: mac ? "⌥" : "Alt",
    Shift: mac ? "⇧" : "Shift",
    Super: mac ? "⌘" : "Super",
    Meta: mac ? "⌘" : "Super",
    Fn: t`Fn / Globe`,
    RightCommand: t`Right Command`,
    CapsLock: t`⇪ Caps Lock`,
    DoubleTap: "×2",
    ArrowLeft: "←",
    ArrowRight: "→",
    ArrowUp: "↑",
    ArrowDown: "↓",
  };
  for (const [either, left, right] of MODIFIER_SIDES) {
    const name = labels[either];
    labels[left] = mac ? `L${name}` : t`Left ${name}`;
    labels[right] = mac ? `R${name}` : t`Right ${name}`;
  }
  return (key: string) => {
    const button = /^Mouse(\d+)$/.exec(key)?.[1];
    if (button) return t`Mouse ${button}`;
    return labels[key] ?? key.replace(/^(Key|Digit)/, "");
  };
}

export function ShortcutKeys({ keys }: { keys: string[] }) {
  const label = useKeyLabel();
  return (
    <span className="inline-flex items-center gap-1">
      {keys.map((key) => (
        <kbd
          key={key}
          className="bg-muted rounded border px-1.5 py-0.5 font-sans text-xs"
        >
          {label(key)}
        </kbd>
      ))}
    </span>
  );
}

// Records one shortcut at a time into `slot`. While recording, every global
// shortcut is released so the keys reach the page; a validation result that
// arrives after the recording ended is dropped.
export function useShortcutRecorder<Slot>({
  validate,
  persist,
}: {
  validate: (value: string, slot: Slot) => Promise<string | null>;
  persist: (value: string, slot: Slot) => Promise<void>;
}) {
  const [editing, setEditing] = useState<Slot | null>(null);
  const attempt = useRef(0);
  const persisting = useRef(false);
  const save = useMutation({
    mutationFn: async ({
      value,
      slot,
      token,
    }: {
      value: string;
      slot: Slot;
      token: number;
    }) => {
      const problem = await validate(value, slot);
      if (token !== attempt.current) return;
      if (problem) throw new Error(problem);
      persisting.current = true;
      try {
        await persist(value, slot);
      } finally {
        persisting.current = false;
      }
    },
    onSuccess: (_, { token }) => {
      if (token === attempt.current) finish();
    },
  });

  function start(slot: Slot) {
    attempt.current += 1;
    save.reset();
    useDictationStatus.setState({ capturingShortcut: true });
    setEditing(slot);
  }

  function finish() {
    if (persisting.current) return;
    attempt.current += 1;
    setEditing(null);
    useDictationStatus.setState({ capturingShortcut: false });
    save.reset();
  }

  useMountEffect(() => () => {
    attempt.current += 1;
    useDictationStatus.setState({ capturingShortcut: false });
  });

  return {
    editing,
    start,
    finish,
    saving: save.isPending,
    error: save.error,
    save: (value: string, slot: Slot) =>
      save.mutate({ value, slot, token: attempt.current }),
    input: () => {
      if (!save.isPending) save.reset();
    },
  };
}

export function ShortcutCaptureHint({
  id,
  doubleTap,
  chords = false,
}: {
  id: string;
  doubleTap: boolean;
  chords?: boolean;
}) {
  if (chords)
    return (
      <p id={id} className="text-muted-foreground text-xs">
        {doubleTap ? (
          <Trans>
            Press the keys you want, hold modifiers alone and let go, press one
            modifier key twice quickly, or click the middle or a side mouse
            button, then press Enter to save. Enter can't be part of a shortcut.
            Press Backspace to clear or Escape to cancel.
          </Trans>
        ) : (
          <Trans>
            Press the keys you want, hold modifiers alone and let go, or click
            the middle or a side mouse button, then press Enter to save. Enter
            can't be part of a shortcut. Press Backspace to clear or Escape to
            cancel.
          </Trans>
        )}{" "}
        {platform() === "linux" && (
          <Trans>
            On Wayland, shortcuts need a key with modifiers, except on Hyprland
            0.57 or newer. For a modifier key alone elsewhere, turn on Local
            transcription API in Settings {">"} Developers and bind{" "}
            <code>librelog dictation toggle</code> to the key in your desktop's
            keyboard settings.
          </Trans>
        )}
      </p>
    );
  return (
    <p id={id} className="text-muted-foreground text-xs">
      {doubleTap ? (
        <Trans>
          Press the keys you want, or press one modifier key twice quickly, then
          press Enter to save. Enter can't be part of a shortcut. Press
          Backspace to clear or Escape to cancel.
        </Trans>
      ) : (
        <Trans>
          Press the keys you want, then press Enter to save. Enter can't be part
          of a shortcut. Press Backspace to clear or Escape to cancel.
        </Trans>
      )}
    </p>
  );
}

// Paused from the tray: nothing is registered until they are resumed.
function PausedShortcuts() {
  const resume = useMutation({
    mutationFn: () => shortcutCommands.setShortcutsPaused(false),
  });
  return (
    <div
      role="status"
      className="flex items-center justify-between gap-4 rounded-md border px-3 py-2"
    >
      <p className="text-muted-foreground text-xs">
        <Trans>
          Librelog's shortcuts are paused. They stay off until you resume them
          or quit Librelog.
        </Trans>
      </p>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={resume.isPending}
        onClick={() => resume.mutate()}
      >
        <Trans>Resume shortcuts</Trans>
      </Button>
    </div>
  );
}

export function DictationShortcuts({
  entries,
}: {
  entries: DictationShortcut[];
}) {
  const shortcuts = entries.map((entry) => entry.shortcut);
  const extras = useExtraDictationShortcuts();
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const cancel = useConfigValue("dictation_cancel_shortcut") || "Escape";
  const { t } = useLingui();
  const mac = platform() === "macos";
  const label = useKeyLabel();
  const titleId = useId();
  const hintId = useId();
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const annotateShortcuts = useAnnotateShortcuts();
  const captureShortcuts = useCaptureShortcuts();
  const presetShortcut = useDictationPresetShortcut();
  const actions = useActionShortcutKeys();
  const paused = useDictationStatus((state) => state.shortcutsPaused);
  const recorder = useShortcutRecorder<number>({
    validate: async (value, index) => {
      const identity = shortcutIdentity(value);
      if (
        shortcuts.some(
          (shortcut, position) =>
            position !== index && shortcutIdentity(shortcut) === identity,
        )
      )
        return t`This shortcut is already in your list.`;
      if (extras.raw && shortcutIdentity(extras.raw) === identity)
        return t`This shortcut already dictates without processing.`;
      if (
        [extras.cleanup, extras.memo].some(
          (extra) => extra && shortcutIdentity(extra) === identity,
        )
      )
        return t`This shortcut already dictates. Choose another one.`;
      // It gives its key up to a dictation shortcut, so it is refused here.
      if (typedText && shortcutIdentity(typedText) === identity)
        return t`This shortcut already cleans up typed text. Choose another one.`;
      if (meeting && shortcutIdentity(meeting) === identity)
        return t`This shortcut already starts and stops meetings. Choose another one.`;
      if (shortcutIdentity(cancel) === identity)
        return t`This shortcut already cancels dictation. Choose another one.`;
      if (actions.some((action) => shortcutIdentity(action) === identity))
        return t`This shortcut is already used by another Librelog shortcut. Choose another one.`;
      const result = await shortcutCommands.validate(
        value,
        pasteLastEnabled ? pasteLast : null,
        annotateShortcuts,
        captureShortcuts,
        presetShortcut,
      );
      return result.status === "error"
        ? localizeExternalMessage(result.error)
        : null;
    },
    persist: (value, index) => {
      const next = entries.slice();
      // A new shortcut starts with the first one's mode.
      next[index] = {
        shortcut: value,
        mode: entries[index]?.mode ?? entries[0]?.mode ?? "tap",
      };
      return persistDictationShortcuts(next);
    },
  });
  const remove = useMutation({
    mutationFn: (index: number) =>
      persistDictationShortcuts(
        entries.filter((_, position) => position !== index),
      ),
  });
  const setMode = useMutation({
    mutationFn: ({
      index,
      mode,
    }: {
      index: number;
      mode: DictationShortcut["mode"];
    }) =>
      persistDictationShortcuts(
        entries.map((entry, position) =>
          position === index ? { ...entry, mode } : entry,
        ),
      ),
  });
  const busy = recorder.saving || remove.isPending || setMode.isPending;
  const full = shortcuts.length >= MAX_DICTATION_SHORTCUTS;
  const error = recorder.error ?? remove.error ?? setMode.error;
  const editing = recorder.editing;

  function start(index: number) {
    remove.reset();
    recorder.start(index);
  }

  const describe = (shortcut: string) =>
    shortcutKeys(shortcut).map(label).join(" ");
  const capture = editing !== null && (
    <ShortcutCapture
      label={t`New dictation shortcut`}
      doubleTap={mac}
      chords
      describedBy={hintId}
      busy={recorder.saving}
      onInput={recorder.input}
      onConfirm={(value) => recorder.save(value, editing)}
      onCancel={recorder.finish}
    />
  );

  return (
    <div data-setting-id="dictation-shortcuts" className="flex flex-col gap-3">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0 flex-1">
          <h3 id={titleId} className="mb-1 text-sm font-medium">
            <Trans>Dictation shortcuts</Trans>
          </h3>
          <p className="text-muted-foreground text-xs">
            <Trans>
              Any of these shortcuts starts dictation, each the way its mode
              says. Click one to change it. You can add up to{" "}
              {MAX_DICTATION_SHORTCUTS}.
            </Trans>
          </p>
        </div>
        <ul
          aria-labelledby={titleId}
          className="flex shrink-0 flex-col items-end gap-1.5"
        >
          {entries.map(({ shortcut, mode }, index) => {
            const keys = describe(shortcut);
            const sides = lonelyModifier(shortcut);
            return (
              <li
                key={`${index}:${shortcut}`}
                className="flex items-center gap-1"
              >
                {editing === index ? (
                  capture
                ) : (
                  <Button
                    type="button"
                    variant="outline"
                    aria-label={t`Change shortcut ${keys}`}
                    disabled={busy}
                    data-shortcut-record={index === 0 || undefined}
                    onClick={() => start(index)}
                  >
                    <ShortcutKeys keys={shortcutKeys(shortcut)} />
                  </Button>
                )}
                {sides && editing !== index && (
                  <ModifierSideSelect
                    label={t`Side for ${keys}`}
                    sides={sides}
                    value={shortcut}
                    disabled={busy}
                    onChange={(next) => recorder.save(next, index)}
                  />
                )}
                <ShortcutModeSelect
                  label={t`Mode for ${keys}`}
                  value={mode}
                  disabled={busy}
                  onChange={(next) => setMode.mutate({ index, mode: next })}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="text-muted-foreground hover:text-foreground"
                  aria-label={t`Remove shortcut ${keys}`}
                  disabled={busy || shortcuts.length <= 1}
                  onClick={() => remove.mutate(index)}
                >
                  <X className="size-4" />
                </Button>
              </li>
            );
          })}
          {editing === shortcuts.length && (
            <li className="flex items-center gap-1 pr-8">{capture}</li>
          )}
        </ul>
      </div>
      {editing !== null && (
        <ShortcutCaptureHint id={hintId} doubleTap={mac} chords />
      )}
      {error && (
        <p role="alert" className="text-destructive text-sm">
          {error.message}
        </p>
      )}
      {paused && <PausedShortcuts />}
      {mac && <SecureInputNotice />}
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={busy || full}
          onClick={() => start(shortcuts.length)}
        >
          <Plus className="size-3.5" />
          <Trans>Add shortcut</Trans>
        </Button>
        {mac &&
          [
            [`${DOUBLE_TAP_PREFIX}AltLeft`, t`Left ⌥ twice`],
            ["Fn", t`Fn / Globe`],
            ["RightCommand", t`Right Command`],
            ["CapsLock", t`Caps Lock`],
          ].map(([value, presetLabel]) => (
            <Button
              key={value}
              type="button"
              size="sm"
              variant="outline"
              disabled={
                busy ||
                full ||
                shortcuts.some(
                  (shortcut) =>
                    shortcutIdentity(shortcut) === shortcutIdentity(value),
                )
              }
              onClick={() => recorder.save(value, shortcuts.length)}
            >
              {presetLabel}
            </Button>
          ))}
      </div>
    </div>
  );
}

// Which of a lone modifier's keys the shortcut takes.
function ModifierSideSelect({
  label,
  sides: [either, left, right],
  value,
  disabled,
  onChange,
}: {
  label: string;
  sides: readonly [string, string, string];
  value: string;
  disabled: boolean;
  onChange: (shortcut: string) => void;
}) {
  const { t } = useLingui();
  return (
    <Select value={value} disabled={disabled} onValueChange={onChange}>
      <SelectTrigger aria-label={label} className="h-9 w-28 text-xs">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={left}>{t`Left`}</SelectItem>
        <SelectItem value={either}>{t`Either side`}</SelectItem>
        <SelectItem value={right}>{t`Right`}</SelectItem>
      </SelectContent>
    </Select>
  );
}

// Keys are read on the window while capturing: WebKit does not focus a button
// when it is clicked, so the button would never receive them. With `chords`,
// modifiers released with nothing else and the middle and side mouse buttons
// are shortcuts too.
export function ShortcutCapture({
  label,
  doubleTap,
  chords = false,
  describedBy,
  busy,
  onInput,
  onConfirm,
  onCancel,
}: {
  label: string;
  doubleTap: boolean;
  chords?: boolean;
  describedBy: string;
  busy: boolean;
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
    ref.current?.focus();
    let lastModifier: { code: string; at: number } | null = null;
    // The modifier keys down now, the most held together since none was,
    // and whether only modifiers were pressed meanwhile.
    const down = new Set<string>();
    let most: string[] = [];
    let alone = false;
    const modifierCode = (event: KeyboardEvent) =>
      event.key === "Fn" ? "Fn" : event.code;
    const update = (next: Partial<typeof capture>) => {
      latest.current.capture = { ...latest.current.capture, ...next };
      setCapture(latest.current.capture);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      const { capture, ready, busy, onInput, onConfirm, onCancel } =
        latest.current;
      const modifiers = heldModifiers(event);
      if (event.key === "Tab" && modifiers.length === 0) return onCancel();
      // Keep app hotkeys, and the page's Escape handling, out of the capture.
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") return onCancel();
      if (!ready || busy || event.repeat) return;
      if (event.key === "Enter") {
        if (capture.pending) onConfirm(capture.pending);
        return;
      }
      onInput();
      if (event.key === "Backspace" && modifiers.length === 0) {
        lastModifier = null;
        return update({ pending: null, held: [] });
      }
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
          lastModifier.at - previous.at < 500
        ) {
          lastModifier = null;
          alone = false;
          return update({
            pending: `${DOUBLE_TAP_PREFIX}${event.code}`,
            held: [],
          });
        }
        return update({ held: modifiers });
      }
      lastModifier = null;
      alone = false;
      update({ pending: [...modifiers, event.code].join("+"), held: [] });
    };
    const onKeyUp = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (MODIFIER_KEYS.includes(event.key)) {
        down.delete(modifierCode(event));
        const { ready, busy } = latest.current;
        if (chords && alone && down.size === 0 && ready && !busy) {
          alone = false;
          return update({ pending: modifierChord(most), held: [] });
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
        return update({
          pending: [...heldModifiers(event), button].join("+"),
          held: [],
        });
      }
      if (!ref.current?.contains(event.target as Node))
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
      tabIndex={0}
      role="textbox"
      aria-label={label}
      aria-describedby={describedBy}
      aria-busy={busy || !prepare.isSuccess}
      className={cn([
        "bg-background flex h-7 min-w-36 items-center justify-center rounded-md border px-2 text-xs",
        "border-ring ring-ring/40 ring-2 outline-none",
      ])}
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
  );
}
