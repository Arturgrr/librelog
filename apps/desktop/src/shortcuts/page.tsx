import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import { MagnifyingGlass } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { useShortcutConflicts, useShortcutStates } from "./bindings";
import { ShortcutCapture } from "./capture";
import { shortcutIdentity, ShortcutKeys, shortcutKeys } from "./keys";
import { ShortcutModeExplainer } from "./modes";
import { PausedShortcuts } from "./paused";
import { useShortcutRecorder } from "./recorder";
import {
  availableShortcuts,
  SHORTCUT_GROUPS,
  type ShortcutGroupId,
} from "./registry";
import { changedFromDefault, ShortcutRow } from "./row";

import { FilterChip } from "~/settings/ai/shared/filter-chips";
import { SettingsPage, SettingsSection } from "~/settings/page";
import { SecureInputNotice } from "~/settings/secure-input-notice";
import { RowCard } from "~/shared/ui/page";
import { SearchBox } from "~/shared/ui/search-box";

type Filter = "all" | "changed" | "unset" | "conflict";

export function SettingsShortcuts() {
  const { i18n, t } = useLingui();
  const states = useShortcutStates();
  const conflicts = useShortcutConflicts();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [pressed, setPressed] = useState<string | null>(null);
  const recorder = useShortcutRecorder<null | "keys">({
    validate: async () => null,
    persist: async (shortcut) => setPressed(shortcut),
  });

  const words = query.trim().toLowerCase();
  const shown = availableShortcuts().filter((definition) => {
    const state = states.get(definition.key)!;
    if (words) {
      const text = `${i18n._(definition.title)} ${definition.description ? i18n._(definition.description()) : ""}`;
      if (!text.toLowerCase().includes(words)) return false;
    }
    if (
      pressed &&
      !state.bindings.some(
        ({ shortcut }) =>
          shortcutIdentity(shortcut) === shortcutIdentity(pressed),
      )
    )
      return false;
    if (filter === "changed") return changedFromDefault(definition.key, state);
    if (filter === "unset") return state.bindings.length === 0;
    if (filter === "conflict") return conflicts.has(definition.key);
    return true;
  });
  const groups = (Object.keys(SHORTCUT_GROUPS) as ShortcutGroupId[]).filter(
    (group) => shown.some((definition) => definition.group === group),
  );
  const filters: [Filter, string][] = [
    ["all", t`All`],
    ["changed", t({ message: "Changed", context: "shortcuts" })],
    ["unset", t`Without a shortcut`],
    [
      "conflict",
      conflicts.size > 0 ? t`In conflict (${conflicts.size})` : t`In conflict`,
    ],
  ];

  return (
    <SettingsPage
      title={<Trans>Shortcuts</Trans>}
      lead={
        <Trans>
          Every shortcut in Librelog. Click one to change it, use + to add
          alternatives (up to 6) and the switch to turn it off without losing
          its keys.
        </Trans>
      }
    >
      <div className="flex flex-col gap-3">
        <PausedShortcuts />
        {platform() === "macos" ? <SecureInputNotice /> : null}
        <div className="flex flex-wrap items-center gap-2">
          <SearchBox
            value={query}
            onChange={setQuery}
            placeholder={t`Search shortcuts...`}
            className="min-w-52 flex-1"
          />
          {recorder.editing ? (
            <ShortcutCapture
              label={t`Keys to look for`}
              doubleTap={platform() === "macos"}
              chords
              busy={recorder.saving}
              onInput={recorder.input}
              onConfirm={(shortcut) => recorder.save(shortcut, "keys")}
              onCancel={recorder.finish}
            />
          ) : (
            <Button variant="outline" onClick={() => recorder.start("keys")}>
              <MagnifyingGlass size={14} />
              {pressed ? (
                <ShortcutKeys keys={shortcutKeys(pressed)} />
              ) : (
                <Trans>Search by keys</Trans>
              )}
            </Button>
          )}
          {pressed ? (
            <Button variant="ghost" onClick={() => setPressed(null)}>
              <Trans>Clear</Trans>
            </Button>
          ) : null}
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div
            role="group"
            aria-label={t`Which shortcuts to show`}
            className="flex flex-wrap gap-2"
          >
            {filters.map(([id, label]) => (
              <FilterChip
                key={id}
                pressed={filter === id}
                onClick={() => setFilter(id)}
              >
                {label}
              </FilterChip>
            ))}
          </div>
          <ShortcutModeExplainer />
        </div>
      </div>
      {groups.length === 0 ? (
        <p className="text-muted-foreground py-10 text-center text-sm">
          {filter === "conflict" ? (
            <Trans>No shortcuts in conflict.</Trans>
          ) : (
            <Trans>No shortcuts found.</Trans>
          )}
        </p>
      ) : (
        groups.map((group) => (
          <SettingsSection
            key={group}
            title={i18n._(SHORTCUT_GROUPS[group])}
            description={
              group === "general" ? (
                <Trans>Work while Librelog is in front.</Trans>
              ) : (
                <Trans>Work in any app.</Trans>
              )
            }
          >
            <RowCard>
              {shown
                .filter((definition) => definition.group === group)
                .map(({ key }) => (
                  <ShortcutRow key={key} shortcut={key} />
                ))}
            </RowCard>
          </SettingsSection>
        ))
      )}
    </SettingsPage>
  );
}
