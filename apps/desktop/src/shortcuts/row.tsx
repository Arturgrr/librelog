import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import type { ReactNode } from "react";

import {
  commands as shortcutCommands,
  type ShortcutMode,
} from "@anlg/plugin-shortcut";
import {
  ArrowCounterClockwise,
  CaretDown,
  Plus,
  WarningCircle,
  X,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { Switch } from "@anlg/ui/components/ui/switch";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import {
  type Binding,
  defaultBindings,
  MAX_SHORTCUTS,
  saveShortcut,
  type ShortcutState,
  useShortcutConflicts,
  useShortcutStates,
} from "./bindings";
import { ShortcutCapture } from "./capture";
import { DesktopShortcutsNote } from "./desktop";
import {
  DOUBLE_TAP_PREFIX,
  lonelyModifier,
  onlyModifiers,
  shortcutIdentity,
  ShortcutKeys,
  shortcutKeys,
  useKeyLabel,
} from "./keys";
import { useModeCopy } from "./modes";
import { useShortcutRecorder } from "./recorder";
import {
  shortcutDefinition,
  type ShortcutKey,
  type ShortcutKind,
} from "./registry";
import { useRegistrationError } from "./status";

import { SHORTCUT_MODES } from "~/dictation/shortcut-modes";
import { localizeExternalMessage } from "~/i18n/external-messages";
import type { SettingId } from "~/settings/search-index";
import { parseInAppShortcut } from "~/shared/command-palette/shortcut";
import { IconButton } from "~/shared/ui/icon-button";

const SEGMENT = cn([
  "hover:bg-hover active:bg-pressed flex h-7 items-center",
  focusRingClassName,
]);

function sameBindings(a: Binding[], b: Binding[]) {
  return (
    a.length === b.length &&
    a.every(
      (binding, index) =>
        shortcutIdentity(binding.shortcut) ===
          shortcutIdentity(b[index]!.shortcut) &&
        binding.mode === b[index]!.mode,
    )
  );
}

export function changedFromDefault(key: ShortcutKey, state: ShortcutState) {
  return !sameBindings(state.bindings, defaultBindings(key));
}

function useValidate(kind: ShortcutKind) {
  const { t } = useLingui();
  return async (shortcut: string) => {
    if (kind === "app") {
      const parsed = parseInAppShortcut(shortcut);
      if (!parsed || parsed.flags.size === 0)
        return t`Use a key with a modifier, such as ⌘ or Ctrl.`;
      const mod = platform() === "macos" ? "metaKey" : "ctrlKey";
      if (
        parsed.flags.size === 1 &&
        parsed.flags.has(mod) &&
        (parsed.code === "KeyK" || parsed.code === "KeyJ")
      )
        return t`Librelog already uses this shortcut. Choose another one.`;
      return null;
    }
    if (kind === "hold")
      return onlyModifiers(shortcut)
        ? null
        : t`Use only modifiers, such as Shift or Control + Option.`;
    const result = await {
      dictation: () => shortcutCommands.validate(shortcut, null, [], [], null),
      cancel: () => shortcutCommands.validateCancel(shortcut, [], []),
      mute: () => shortcutCommands.validateMute(shortcut, []),
      suggestion: () => shortcutCommands.validateAutocomplete(shortcut, []),
      action: () => shortcutCommands.validateAction(shortcut, []),
    }[kind]();
    return result.status === "error"
      ? localizeExternalMessage(result.error)
      : null;
  };
}

/**
 * One shortcut, the same wherever it shows: its keys, up to six ways to
 * press it, a switch that keeps them while off, and the way back to the
 * default.
 */
export function ShortcutRow({ shortcut: key }: { shortcut: ShortcutKey }) {
  const { i18n } = useLingui();
  const definition = shortcutDefinition(key);
  const state = useShortcutStates().get(key)!;
  const conflict = useShortcutConflicts().get(key);
  const failure = useRegistrationError(key);
  const other = conflict ? shortcutDefinition(conflict.other) : null;
  return (
    <ShortcutEditor
      id={definition.id}
      kind={definition.kind}
      title={i18n._(definition.title)}
      description={
        definition.description ? i18n._(definition.description()) : undefined
      }
      state={state}
      modes={key === "dictation_shortcuts"}
      defaults={defaultBindings(key)}
      conflict={
        conflict && other
          ? { shortcut: conflict.shortcut, other: i18n._(other.title) }
          : undefined
      }
      failure={failure}
      onSave={(change) => saveShortcut(key, change)}
    />
  );
}

/** The editor behind every shortcut, for one with settings of its own too. */
export function ShortcutEditor({
  id,
  kind,
  title,
  description,
  state,
  modes = false,
  max = MAX_SHORTCUTS,
  defaults,
  conflict,
  failure,
  className,
  onSave,
}: {
  id?: SettingId;
  kind: ShortcutKind;
  title: string;
  description?: ReactNode;
  state: ShortcutState;
  /** Each way to press it says how it triggers. */
  modes?: boolean;
  max?: number;
  defaults: Binding[];
  conflict?: { shortcut: string; other: string };
  failure?: string | null;
  className?: string;
  onSave: (change: (current: ShortcutState) => ShortcutState) => Promise<void>;
}) {
  const { t } = useLingui();
  const label = useKeyLabel();
  const validate = useValidate(kind);
  const written = (shortcut: string) =>
    shortcutKeys(shortcut).map(label).join(" ");
  const recorder = useShortcutRecorder<number>({
    validate: async (value, index) =>
      state.bindings.some(
        (binding, position) =>
          position !== index &&
          shortcutIdentity(binding.shortcut) === shortcutIdentity(value),
      )
        ? t`This shortcut is already in your list.`
        : validate(value),
    persist: (value, index) =>
      onSave((current) => {
        const bindings = current.bindings.slice();
        bindings[Math.min(index, bindings.length)] = {
          shortcut: value,
          // A new shortcut starts with the first one's mode.
          ...(modes && {
            mode:
              current.bindings[index]?.mode ??
              current.bindings[0]?.mode ??
              "tap",
          }),
        };
        return { on: true, bindings };
      }),
  });
  const save = useMutation({
    mutationFn: (change: (current: ShortcutState) => ShortcutState) =>
      onSave(change),
  });
  const busy = recorder.saving || save.isPending;
  const error = recorder.error ?? save.error;
  const change = (next: (current: ShortcutState) => ShortcutState) => {
    recorder.finish();
    save.mutate(next);
  };
  const capture = (index: number) => (
    <ShortcutCapture
      label={t`New shortcut for ${title}`}
      doubleTap={kind === "dictation" && platform() === "macos"}
      chords={kind === "dictation" || kind === "hold"}
      tab={kind === "suggestion"}
      busy={recorder.saving}
      onInput={recorder.input}
      onConfirm={(value) => recorder.save(value, index)}
      onCancel={recorder.finish}
    >
      {kind === "dictation" ? (
        <OtherKeys onSelect={(value) => recorder.save(value, index)} />
      ) : null}
      <button
        type="button"
        aria-label={t`Cancel`}
        onClick={recorder.finish}
        className={cn([SEGMENT, "text-icon-muted rounded-r-md px-1"])}
      >
        <X size={14} />
      </button>
    </ShortcutCapture>
  );

  return (
    <div
      data-setting-id={id}
      className={cn([
        "flex flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-sm px-3.5 py-3",
        "transition-[outline-color] duration-500",
        "data-[setting-highlighted]:outline-ring data-[setting-highlighted]:outline-2 data-[setting-highlighted]:-outline-offset-2",
        className,
      ])}
    >
      <div className="min-w-52 flex-1">
        <h3 className="text-sm font-medium">{title}</h3>
        {description ? (
          <p className="text-muted-foreground mt-0.5 text-xs">{description}</p>
        ) : null}
        {conflict ? (
          <p className="text-danger mt-1 flex items-center gap-1 text-xs">
            <WarningCircle size={13} className="shrink-0" />
            <ConflictText
              keys={written(conflict.shortcut)}
              other={conflict.other}
            />
          </p>
        ) : null}
        {error ? (
          <p role="alert" className="text-danger mt-1 text-xs">
            {error.message}
          </p>
        ) : null}
        {state.on && failure && !error ? (
          <p role="alert" className="text-danger mt-1 text-xs">
            {localizeExternalMessage(failure)}
          </p>
        ) : null}
        <DesktopShortcutsNote
          shortcuts={
            state.on ? state.bindings.map(({ shortcut }) => shortcut) : []
          }
        />
      </div>
      <div className="ml-auto flex max-w-full min-w-0 items-center gap-2">
        <ul
          aria-label={t`Shortcuts for ${title}`}
          className="flex flex-wrap items-center justify-end gap-1.5"
        >
          {state.bindings.map((binding, index) =>
            recorder.editing === index ? (
              <li key={index}>{capture(index)}</li>
            ) : (
              <li
                key={index}
                className="bg-button-neutral shadow-button-neutral flex h-7 items-center rounded-md"
              >
                <button
                  type="button"
                  aria-label={t`Change shortcut ${written(binding.shortcut)}`}
                  disabled={busy}
                  data-shortcut-record={index === 0 || undefined}
                  onClick={() => recorder.start(index)}
                  className={cn([
                    SEGMENT,
                    "rounded-l-md px-1.5",
                    !state.on && "opacity-50",
                  ])}
                >
                  <ShortcutKeys keys={shortcutKeys(binding.shortcut)} />
                </button>
                {kind === "dictation" || kind === "hold" ? (
                  <BindingMenu
                    binding={binding}
                    label={written(binding.shortcut)}
                    disabled={busy}
                    onChange={(next) =>
                      change((current) => ({
                        ...current,
                        bindings: current.bindings.map((existing, position) =>
                          position === index ? next : existing,
                        ),
                      }))
                    }
                  />
                ) : null}
                <button
                  type="button"
                  aria-label={t`Remove shortcut ${written(binding.shortcut)}`}
                  disabled={busy}
                  onClick={() =>
                    change((current) => ({
                      ...current,
                      bindings: current.bindings.filter(
                        (_, position) => position !== index,
                      ),
                    }))
                  }
                  className={cn([
                    SEGMENT,
                    "text-icon-muted hover:text-icon rounded-r-md px-1",
                  ])}
                >
                  <X size={13} />
                </button>
              </li>
            ),
          )}
          {recorder.editing === state.bindings.length ? (
            <li>{capture(state.bindings.length)}</li>
          ) : state.bindings.length === 0 ? (
            <li>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy}
                data-shortcut-record
                onClick={() => recorder.start(0)}
              >
                <Plus size={14} />
                <Trans>Add shortcut</Trans>
              </Button>
            </li>
          ) : state.bindings.length < max ? (
            <li>
              <IconButton
                label={t`Add another shortcut`}
                disabled={busy}
                onClick={() => recorder.start(state.bindings.length)}
              >
                <Plus size={15} />
              </IconButton>
            </li>
          ) : null}
        </ul>
        {!sameBindings(state.bindings, defaults) ? (
          <IconButton
            label={t`Back to the default`}
            disabled={busy}
            onClick={() =>
              change(() => ({ on: defaults.length > 0, bindings: defaults }))
            }
          >
            <ArrowCounterClockwise size={14} />
          </IconButton>
        ) : null}
        {max > 1 ? (
          <Switch
            aria-label={t`Turn on ${title}`}
            checked={state.on}
            disabled={busy || state.bindings.length === 0}
            onCheckedChange={(on) => change((current) => ({ ...current, on }))}
          />
        ) : null}
      </div>
    </div>
  );
}

function ConflictText({ keys, other }: { keys: string; other: string }) {
  return (
    <Trans>
      {keys} is also used by “{other}”.
    </Trans>
  );
}

/** How one dictation shortcut triggers, and which side of a lone modifier. */
function BindingMenu({
  binding,
  label,
  disabled,
  onChange,
}: {
  binding: Binding;
  label: string;
  disabled: boolean;
  onChange: (next: Binding) => void;
}) {
  const { t } = useLingui();
  const copy = useModeCopy();
  const sides = lonelyModifier(binding.shortcut);
  if (!binding.mode && !sides) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={t`Mode for ${label}`}
          disabled={disabled}
          className={cn([
            SEGMENT,
            "text-muted-foreground hover:text-foreground gap-0.5 px-1 text-xs",
          ])}
        >
          {binding.mode ? copy[binding.mode].name : null}
          <CaretDown size={12} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {binding.mode ? (
          <DropdownMenuRadioGroup
            value={binding.mode}
            onValueChange={(mode) =>
              onChange({ ...binding, mode: mode as ShortcutMode })
            }
          >
            {SHORTCUT_MODES.map((mode) => (
              <DropdownMenuRadioItem key={mode} value={mode}>
                {copy[mode].name}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        ) : null}
        {sides ? (
          <>
            {binding.mode ? <DropdownMenuSeparator /> : null}
            <DropdownMenuLabel>
              <Trans>Which key</Trans>
            </DropdownMenuLabel>
            <DropdownMenuRadioGroup
              value={binding.shortcut}
              onValueChange={(shortcut) => onChange({ ...binding, shortcut })}
            >
              <DropdownMenuRadioItem value={sides[1]}>
                <Trans>Left</Trans>
              </DropdownMenuRadioItem>
              <DropdownMenuRadioItem value={sides[0]}>
                <Trans>Either side</Trans>
              </DropdownMenuRadioItem>
              <DropdownMenuRadioItem value={sides[2]}>
                <Trans>Right</Trans>
              </DropdownMenuRadioItem>
            </DropdownMenuRadioGroup>
          </>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Keys a page can't read, to choose from a list while recording. */
function OtherKeys({ onSelect }: { onSelect: (shortcut: string) => void }) {
  const { t } = useLingui();
  if (platform() !== "macos") return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={t`Other keys`}
          className={cn([SEGMENT, "text-icon-muted px-1"])}
        >
          <CaretDown size={14} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" data-shortcut-presets>
        {[
          ["Fn", t`Fn / Globe`],
          [`${DOUBLE_TAP_PREFIX}AltLeft`, t`Left ⌥ twice`],
          ["RightCommand", t`Right Command`],
          ["CapsLock", t`Caps Lock`],
        ].map(([value, name]) => (
          <DropdownMenuItem key={value} onSelect={() => onSelect(value!)}>
            {name}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
