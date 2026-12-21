import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import {
  Check,
  Copy,
  DownloadSimple,
  ShareNetwork,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";

import { summarizeActivity } from "./activity";
import { useDictationSummary, useDurationFormat } from "./dictation-section";
import { useActivity } from "./queries";
import { buildShareCardSvg, shareCardPng } from "./share-card";

import { useNow, useTimezone, useWeekStartsOn } from "~/shared/hooks/useNow";

function useShareCardSvg() {
  const { t, i18n } = useLingui();
  const activity = useActivity();
  const now = useNow();
  const timezone = useTimezone();
  const weekStartsOn = useWeekStartsOn();
  const meetings = summarizeActivity(
    activity.data ?? [],
    now,
    timezone,
    weekStartsOn,
    "all",
  );
  const { stats: dictation } = useDictationSummary();
  const duration = useDurationFormat();
  const number = new Intl.NumberFormat(i18n.locale);
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "long" });

  return buildShareCardSvg({
    title: t`My Librelog insights`,
    subtitle: t`All time, as of ${date.format(now)}`,
    sections: [
      {
        heading: t`Meetings`,
        metrics: [
          {
            label: t`Conversations`,
            value: number.format(meetings.conversations),
          },
          {
            label: t`Hours transcribed`,
            value: number.format(Math.round(meetings.hours * 10) / 10),
          },
          { label: t`Active days`, value: number.format(meetings.activeDays) },
          { label: t`Weekly streak`, value: number.format(meetings.streak) },
        ],
      },
      {
        heading: t`Dictation`,
        metrics: [
          { label: t`Words`, value: number.format(dictation.words) },
          { label: t`Dictations`, value: number.format(dictation.dictations) },
          { label: t`Time saved`, value: duration(dictation.timeSavedMs) },
          {
            label: t`Words per minute`,
            value:
              dictation.wordsPerMinute === null
                ? "—"
                : number.format(dictation.wordsPerMinute),
          },
        ],
      },
    ],
    footer: t`Transcribed on my own computer with Librelog`,
  });
}

export function ShareInsightsButton() {
  const [open, setOpen] = useState(false);

  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        <ShareNetwork className="size-3.5" aria-hidden="true" />
        <Trans>Share card</Trans>
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        {open && <ShareCardContent />}
      </Dialog>
    </>
  );
}

function ShareCardContent() {
  const { t } = useLingui();
  const svg = useShareCardSvg();
  const copy = useMutation({
    mutationFn: async () => {
      const png = await shareCardPng(svg);
      await navigator.clipboard.write([
        new ClipboardItem({ "image/png": png }),
      ]);
    },
  });
  const saveCard = useMutation({
    mutationFn: async () => {
      const path = await save({
        defaultPath: "librelog-insights.svg",
        filters: [{ name: "SVG", extensions: ["svg"] }],
      });
      if (!path) return false;
      const result = await fs2Commands.writeTextFile(path, svg);
      if (result.status === "error") throw new Error(result.error);
      return true;
    },
  });

  return (
    <DialogContent className="max-w-2xl">
      <DialogHeader>
        <DialogTitle>
          <Trans>Share your insights</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>
            The card shows only totals: no titles, names, apps or text. It stays
            on this computer unless you copy or save it.
          </Trans>
        </DialogDescription>
      </DialogHeader>
      <img
        src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`}
        alt={t`Insights card preview`}
        className="w-full rounded-xl"
      />
      {(copy.isError || saveCard.isError) && (
        <p role="alert" className="text-destructive text-xs">
          {copy.isError ? (
            <Trans>Could not copy the image. Save it as a file instead.</Trans>
          ) : (
            <Trans>Could not save the card. Please try again.</Trans>
          )}
        </p>
      )}
      <DialogFooter>
        <Button
          variant="outline"
          disabled={saveCard.isPending}
          onClick={() => saveCard.mutate()}
        >
          {saveCard.data ? (
            <Check className="size-3.5" aria-hidden="true" />
          ) : (
            <DownloadSimple className="size-3.5" aria-hidden="true" />
          )}
          <Trans>Save as SVG</Trans>
        </Button>
        <Button disabled={copy.isPending} onClick={() => copy.mutate()}>
          {copy.isSuccess ? (
            <Check className="size-3.5" aria-hidden="true" />
          ) : (
            <Copy className="size-3.5" aria-hidden="true" />
          )}
          <Trans>Copy image</Trans>
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
