import { Trans, useLingui } from "@lingui/react/macro";

import { CaretRight, CheckCircle, Circle, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { type SetupItem, type SetupItemId, useSetupItems } from "./checklist";

import { openSettingsPage, revealSetting } from "~/settings/links";
import { useSetSettingValue, useSettingsReady } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { IconButton } from "~/shared/ui/icon-button";
import { RowCard } from "~/shared/ui/page";

function useSetupTexts(): Record<
  SetupItemId,
  { title: string; detail: string }
> {
  const { t } = useLingui();
  return {
    permissions: {
      title: t`macOS permissions`,
      detail: t`Microphone, system audio and Accessibility.`,
    },
    transcription: {
      title: t`Transcription model`,
      detail: t`Turns meetings and dictations into text.`,
    },
    intelligence: {
      title: t`AI model`,
      detail: t`Writes summaries and answers the chat.`,
    },
    languages: {
      title: t`Languages you speak`,
      detail: t`Transcription listens for them.`,
    },
    dictation: {
      title: t`Dictation`,
      detail: t`Speak and have the text typed in any app.`,
    },
    capture: {
      title: t`Screenshots and recordings`,
      detail: t`Capture the screen with a shortcut.`,
    },
    annotate: {
      title: t`Annotate`,
      detail: t`Record the screen while you explain, for an agent to read.`,
    },
    "about-me": {
      title: t`About me`,
      detail: t`Tells the assistant who you are.`,
    },
    dictionary: {
      title: t`Dictionary`,
      detail: t`Names and terms to be written right.`,
    },
  };
}

function openSetupItem({ place, row }: SetupItem) {
  openSettingsPage(place.tab, place.section ?? undefined);
  if (row) revealSetting(row);
}

/** How many the home screen lists, so the recent notes stay in view. */
const NEXT_ITEMS = 4;

/**
 * What to set up next, on the home screen: gone once nothing is, or when
 * the person closes it. Settings › General shows the whole list.
 */
export function SetupCard() {
  const { t } = useLingui();
  const ready = useSettingsReady();
  const hidden = useConfigValue("setup_checklist_hidden");
  const setHidden = useSetSettingValue("setup_checklist_hidden");
  const items = useSetupItems();
  const texts = useSetupTexts();
  const left = items.filter((item) => !item.done);
  if (!ready || hidden || left.length === 0) return null;
  const done = items.length - left.length;
  const total = items.length;

  return (
    <section
      aria-label={t`Finish setting up`}
      className="border-border-muted bg-layer-2 flex flex-col gap-1 rounded-lg border p-2"
    >
      <div className="flex items-center gap-2 pl-2">
        <h3 className="font-ui-medium min-w-0 flex-1 text-sm">
          <Trans>Finish setting up</Trans>
        </h3>
        <span className="text-muted-foreground text-xs">
          <Trans>
            {done} of {total}
          </Trans>
        </span>
        <IconButton label={t`Dismiss`} onClick={() => setHidden(true)}>
          <X size={14} />
        </IconButton>
      </div>
      <ul className="flex flex-col">
        {left.slice(0, NEXT_ITEMS).map((item) => (
          <li key={item.id}>
            <button
              type="button"
              onClick={() => openSetupItem(item)}
              className={cn([
                "hover:bg-hover flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left",
                focusRingClassName,
              ])}
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate text-sm">
                  {texts[item.id].title}
                </span>
                <span className="text-muted-foreground block text-xs">
                  {texts[item.id].detail}
                </span>
              </span>
              <CaretRight
                size={12}
                className="text-icon-faint shrink-0"
                aria-hidden
              />
            </button>
          </li>
        ))}
      </ul>
      {left.length > NEXT_ITEMS ? (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="self-start"
          onClick={() => {
            openSettingsPage("app");
            revealSetting("setup-checklist");
          }}
        >
          <Trans>See all</Trans>
        </Button>
      ) : null}
    </section>
  );
}

/** Every feature with its state, and whether the home screen lists the rest. */
export function SetupList() {
  const hidden = useConfigValue("setup_checklist_hidden");
  const setHidden = useSetSettingValue("setup_checklist_hidden");
  const items = useSetupItems();
  const texts = useSetupTexts();

  return (
    <>
      <RowCard>
        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => openSetupItem(item)}
            className={cn([
              "hover:bg-hover flex w-full items-center gap-3 px-3.5 py-2.5 text-left text-sm",
              focusRingClassName,
              "focus-visible:-outline-offset-2",
            ])}
          >
            {item.done ? (
              <CheckCircle size={16} className="shrink-0" aria-hidden />
            ) : (
              <Circle
                size={16}
                className="text-icon-faint shrink-0"
                aria-hidden
              />
            )}
            <span className="flex min-w-0 flex-1 flex-col gap-0.5">
              {texts[item.id].title}
              <span className="text-muted-foreground text-xs">
                {texts[item.id].detail}
              </span>
            </span>
            <span className="text-muted-foreground shrink-0 text-xs">
              {item.done ? <Trans>Ready</Trans> : <Trans>Not set up</Trans>}
            </span>
          </button>
        ))}
      </RowCard>
      <SettingSwitchRow
        id="setup-checklist"
        title={<Trans>Show what's left on the home screen</Trans>}
        description={
          <Trans>
            Lists the features above that aren't ready, beside your tasks.
          </Trans>
        }
        checked={!hidden}
        onChange={(show) => setHidden(!show)}
      />
    </>
  );
}
