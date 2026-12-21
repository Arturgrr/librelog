import { Trans, useLingui } from "@lingui/react/macro";
import { useRef, useState } from "react";
import { useDebounceCallback } from "usehooks-ts";

import { Plus, X } from "@anlg/ui/components/icons";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import {
  closeScratchpadTab,
  MAX_SCRATCHPAD_TABS,
  parseScratchpadTabs,
  type ScratchpadTab,
  scratchpadTabLabel,
} from "./tabs";

import { setSettingValue, useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { StandaloneWindowShell } from "~/shared/window-shell";

const SAVE_DELAY_MS = 400;

/**
 * The floating scratchpad: quick notes in tabs, kept over other apps.
 * Dictation types into it as into any field.
 */
export function ScratchpadScreen() {
  const ready = useSettingsReady();
  const stored = useConfigValue("scratchpad_tabs");
  if (!ready) return <div className="bg-background h-full" />;
  return <Scratchpad initial={parseScratchpadTabs(stored)} />;
}

// What is typed here is the truth once loaded: a stored value arriving back
// from its own save would otherwise move the caret mid-word.
function Scratchpad({ initial }: { initial: ScratchpadTab[] }) {
  const { t } = useLingui();
  const [tabs, setTabs] = useState(initial);
  const [activeId, setActiveId] = useState(initial[0]!.id);
  const editor = useRef<HTMLTextAreaElement>(null);
  const save = useDebounceCallback(
    (next: ScratchpadTab[]) =>
      void setSettingValue("scratchpad_tabs", JSON.stringify(next)).catch(
        (error) => console.error("[scratchpad] save", error),
      ),
    SAVE_DELAY_MS,
  );
  const active = tabs.find((tab) => tab.id === activeId) ?? tabs[0]!;

  useMountEffect(() => () => save.flush());

  const update = (next: ScratchpadTab[]) => {
    setTabs(next);
    save(next);
  };
  const show = (id: string) => {
    setActiveId(id);
    requestAnimationFrame(() => editor.current?.focus());
  };

  return (
    <StandaloneWindowShell>
      <div className="bg-background text-foreground flex h-full flex-col pt-10">
        <div
          role="tablist"
          aria-label={t`Scratchpad tabs`}
          className="scrollbar-soft flex shrink-0 items-center gap-1 overflow-x-auto px-2 pb-2"
        >
          {tabs.map((tab) => (
            <div
              key={tab.id}
              className={cn([
                "group flex max-w-40 shrink-0 items-center rounded-md text-xs",
                tab.id === active.id
                  ? "bg-muted text-foreground"
                  : "text-muted-foreground hover:bg-muted/60",
              ])}
            >
              <button
                type="button"
                role="tab"
                aria-selected={tab.id === active.id}
                className="truncate py-1 pl-2"
                onClick={() => show(tab.id)}
              >
                {scratchpadTabLabel(tab) ?? t`Untitled`}
              </button>
              <button
                type="button"
                aria-label={t`Close tab`}
                className="px-1 py-1 opacity-60 hover:opacity-100"
                onClick={() => {
                  const next = closeScratchpadTab(tabs, tab.id);
                  update(next.tabs);
                  show(next.activeId);
                }}
              >
                <X className="size-3" />
              </button>
            </div>
          ))}
          {tabs.length < MAX_SCRATCHPAD_TABS && (
            <button
              type="button"
              aria-label={t`New tab`}
              className="text-muted-foreground hover:text-foreground shrink-0 rounded-md p-1"
              onClick={() => {
                const tab = { id: crypto.randomUUID(), title: "", text: "" };
                update([...tabs, tab]);
                show(tab.id);
              }}
            >
              <Plus className="size-3.5" />
            </button>
          )}
        </div>
        <textarea
          ref={editor}
          autoFocus
          aria-label={t`Scratchpad`}
          value={active.text}
          placeholder={t`Type or dictate a note…`}
          className="min-h-0 flex-1 resize-none bg-transparent px-4 pb-4 text-sm leading-6 outline-none"
          onChange={(event) =>
            update(
              tabs.map((tab) =>
                tab.id === active.id
                  ? { ...tab, text: event.target.value }
                  : tab,
              ),
            )
          }
        />
        <p className="text-muted-foreground px-4 pb-2 text-[11px]">
          <Trans>Saved as you type.</Trans>
        </p>
      </div>
    </StandaloneWindowShell>
  );
}
