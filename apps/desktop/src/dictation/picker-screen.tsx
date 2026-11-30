import { Trans, useLingui } from "@lingui/react/macro";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import { Kbd } from "@anlg/ui/components/ui/kbd";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { useDictationHistory } from "./history/queries";
import { isFailedDictation } from "./history/store";
import { PICKER_CHOSEN, PICKER_CLOSED, PICKER_OPENED } from "./picker";

import { StandaloneWindowShell } from "~/shared/window-shell";

const SHOWN = 50;

function close() {
  void emit(PICKER_CLOSED);
}

/**
 * The dictation picker's window: your history, newest first, searchable, with
 * the selected dictation's whole text beside it. Return pastes it into the
 * app the picker was opened over; Escape, or leaving the window, closes it.
 */
export function DictationPickerScreen() {
  const { t, i18n } = useLingui();
  const [search, setSearch] = useState("");
  const [query] = useDebounceValue(search, 150);
  const [selected, setSelected] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const rows = useRef<HTMLUListElement>(null);
  const { entries, isLoading } = useDictationHistory(query, SHOWN);
  const items = entries.filter(
    (entry) => !isFailedDictation(entry) && (entry.finalText || entry.rawText),
  );
  const index = Math.max(Math.min(selected, items.length - 1), 0);
  const choice = items[index];
  const text = choice ? choice.finalText || choice.rawText : "";
  const time = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });

  // A window losing focus before it ever had it is still opening.
  const focusedOnce = useRef(false);

  useMountEffect(() => {
    const window = getCurrentWindow();
    const reset = () => {
      setSearch("");
      setSelected(0);
      focusedOnce.current = false;
      input.current?.focus();
    };
    const stops = [
      listen(PICKER_OPENED, reset),
      window.onFocusChanged(({ payload: focused }) => {
        if (focused) {
          focusedOnce.current = true;
          input.current?.focus();
        } else if (focusedOnce.current) {
          focusedOnce.current = false;
          close();
        }
      }),
    ];
    return () => {
      for (const stop of stops) void stop.then((unlisten) => unlisten());
    };
  });

  useEffect(() => {
    rows.current
      ?.querySelector(`[data-index="${index}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const paste = () => {
    if (!text) return;
    focusedOnce.current = false;
    void emit(PICKER_CHOSEN, { text });
  };

  return (
    <StandaloneWindowShell>
      <div
        className="bg-background text-foreground flex h-full flex-col gap-3 p-4 pt-10"
        onKeyDown={(event) => {
          if (
            event.key === "ArrowDown" ||
            (event.key === "Tab" && !event.shiftKey)
          ) {
            event.preventDefault();
            setSelected(Math.min(index + 1, items.length - 1));
          } else if (
            event.key === "ArrowUp" ||
            (event.key === "Tab" && event.shiftKey)
          ) {
            event.preventDefault();
            setSelected(Math.max(index - 1, 0));
          } else if (event.key === "Enter") {
            event.preventDefault();
            paste();
          } else if (event.key === "Escape") {
            event.preventDefault();
            close();
          }
        }}
      >
        <input
          ref={input}
          autoFocus
          value={search}
          onChange={(event) => {
            setSearch(event.currentTarget.value);
            setSelected(0);
          }}
          placeholder={t`Search your dictations`}
          aria-label={t`Search your dictations`}
          aria-controls="dictation-picker-list"
          className={cn([
            "border-input bg-background h-9 w-full rounded-md border px-3 text-sm",
            "focus-visible:ring-ring outline-none focus-visible:ring-2",
          ])}
        />
        <div className="flex min-h-0 flex-1 gap-3">
          <ul
            ref={rows}
            id="dictation-picker-list"
            role="listbox"
            aria-label={t`Dictations`}
            className="flex w-56 shrink-0 flex-col gap-1 overflow-y-auto"
          >
            {items.map((entry, row) => (
              <li
                key={entry.id}
                data-index={row}
                role="option"
                aria-selected={row === index}
                className={cn([
                  "flex cursor-default flex-col gap-0.5 rounded-md px-2 py-1.5",
                  row === index ? "bg-muted" : "hover:bg-muted/50",
                ])}
                onClick={() => (row === index ? paste() : setSelected(row))}
              >
                <span className="line-clamp-1 text-sm">
                  {entry.finalText || entry.rawText}
                </span>
                <span className="text-muted-foreground line-clamp-1 text-xs">
                  {time.format(new Date(entry.createdAt))}
                  {entry.targetAppName && ` · ${entry.targetAppName}`}
                </span>
              </li>
            ))}
            {!isLoading && items.length === 0 && (
              <li className="text-muted-foreground px-2 py-1.5 text-sm">
                {query ? (
                  <Trans>No dictation matches.</Trans>
                ) : (
                  <Trans>There's no dictation to paste yet.</Trans>
                )}
              </li>
            )}
          </ul>
          <div className="bg-muted/40 min-w-0 flex-1 overflow-y-auto rounded-md p-3">
            <p className="text-sm break-words whitespace-pre-wrap">{text}</p>
          </div>
        </div>
        <p className="text-muted-foreground flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
          <span>
            <Kbd>↵</Kbd> <Trans>Paste</Trans>
          </span>
          <span>
            <Kbd>↑</Kbd> <Kbd>↓</Kbd> <Trans>Choose</Trans>
          </span>
          <span>
            <Kbd>Esc</Kbd> <Trans>Close</Trans>
          </span>
        </p>
      </div>
    </StandaloneWindowShell>
  );
}
