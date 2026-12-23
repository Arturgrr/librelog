import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import {
  commands as screenHistory,
  type Moment,
} from "@anlg/plugin-screen-history";
import { CaretLeft, CaretRight } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { ScreenTextStatus } from "./dictation-screen-text";
import { ExclusionsForm } from "./exclusions-form";
import { ChosenModelSetting } from "./general/chosen-model";
import { HistoryBlocked, HistoryShortcut, HoldReason } from "./replay";

import { useChosenLanguageModel } from "~/ai/hooks";
import { annotateOnLinux } from "~/annotate/system";
import { MarkdownPreview } from "~/chat/components/message/tool/shared";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { pauseScreenMemory } from "~/screen-history/lifecycle";
import { dayOf, writeRecap } from "~/screen-history/recap";
import { useScreenHistoryStatus } from "~/screen-history/state";
import { screenHistoryAvailable, unwrap } from "~/screen-history/system";
import { SettingsPageTitle } from "~/settings/page-title";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";

const KEY = "screen-memory";
const DAYS = [1, 3, 7, 14, 30, 90];
const SIZES_MB = [512, 1024, 2048, 5120, 10240];

function useMemoryUsage() {
  return useQuery({
    queryKey: [KEY, "usage"],
    queryFn: async () => unwrap(await screenHistory.memoryUsage()),
    refetchInterval: 30_000,
  });
}

/** Everything the screen memory has: its switch, what it holds, its limits. */
export function SettingsScreenMemory() {
  const { t } = useLingui();
  const enabled = useConfigValue("screen_memory_enabled");
  const setEnabled = useSetSettingValue("screen_memory_enabled");
  const usage = useMemoryUsage();
  const holds = (usage.data?.moments ?? 0) > 0;

  if (!screenHistoryAvailable()) {
    return (
      <div className="flex flex-col gap-8">
        <SettingsPageTitle title={<Trans>Screen memory</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            The screen memory is available in the apps downloaded from the
            website.
          </Trans>
        </p>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Screen memory</Trans>} />
      <div className="flex flex-col gap-6">
        <SettingSwitchRow
          id="enable-screen-memory"
          title={<Trans>Remember what was on screen</Trans>}
          description={
            <Trans>
              Experimental. Every 10 seconds, takes a picture of the window in
              front and reads its text, so you can find it later. Both stay on
              this computer and are never synced. Locked screens, password
              managers and private windows are left out.
            </Trans>
          }
          checked={enabled}
          onChange={setEnabled}
        />
        {enabled && (
          <>
            <MemoryState />
            <ScreenTextStatus />
            {annotateOnLinux() && (
              <p className="text-muted-foreground text-xs">
                <Trans>
                  On Wayland, only windows that run through XWayland can be
                  pictured. The others are skipped.
                </Trans>
              </p>
            )}
            <HistoryShortcut
              id="screen-memory-shortcut"
              setting="screen_memory_shortcut"
              title={<Trans>Pause screen memory shortcut</Trans>}
              description={
                <Trans>Pauses the screen memory, or resumes it.</Trans>
              }
              captureLabel={t`New Pause screen memory shortcut`}
            />
          </>
        )}
      </div>
      {(enabled || holds) && <MemorySearch />}
      {(enabled || holds) && <DailyRecap />}
      {enabled && <LeftOut />}
      {(enabled || holds) && <Limits />}
    </div>
  );
}

function MemoryState() {
  const status = useScreenHistoryStatus((state) => state.status?.memory);
  const pause = useMutation({ mutationFn: pauseScreenMemory });
  const off = !status || status.phase === "off";
  return (
    <div className="flex items-center justify-between gap-4">
      <p className="text-muted-foreground text-xs" role="status">
        {off ? (
          <HistoryBlocked />
        ) : status.phase === "on" ? (
          <Trans>On. Librelog's menu shows it while it runs.</Trans>
        ) : status.phase === "held" && status.hold ? (
          <HoldReason hold={status.hold} />
        ) : (
          <span className="text-destructive">
            {localizeExternalMessage(status.error ?? "")}
          </span>
        )}
      </p>
      {!off && status.phase !== "failed" && (
        <Button
          variant="outline"
          size="sm"
          disabled={pause.isPending}
          onClick={() => pause.mutate(!status.paused)}
        >
          {status.paused ? <Trans>Resume</Trans> : <Trans>Pause</Trans>}
        </Button>
      )}
    </div>
  );
}

function MemorySearch() {
  const { t, i18n } = useLingui();
  const [search, setSearch] = useState("");
  const [words] = useDebounceValue(search, 200);
  const [open, setOpen] = useState<number | null>(null);
  const found = useQuery({
    queryKey: [KEY, "search", words],
    queryFn: async () => unwrap(await screenHistory.searchMemory(words, null)),
    refetchInterval: 30_000,
    placeholderData: (previous) => previous,
  });
  const format = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });
  const moments = found.data ?? [];
  // Without words, only the newest: the rest is for the search to find.
  const shown = words.trim() ? moments : moments.slice(0, 10);

  return (
    <section className="flex flex-col gap-3">
      <h2 className="text-sm font-medium">
        <Trans>Find something you saw</Trans>
      </h2>
      <Input
        type="search"
        value={search}
        placeholder={t`Search text, apps, websites and titles`}
        aria-label={t`Search the screen memory`}
        onChange={(event) => setSearch(event.target.value)}
      />
      {found.isError ? (
        <p role="alert" className="text-destructive text-sm">
          {localizeExternalMessage(found.error.message)}
        </p>
      ) : (
        shown.length === 0 &&
        !found.isLoading && (
          <p className="text-muted-foreground text-sm">
            {words.trim() ? (
              <Trans>Nothing found.</Trans>
            ) : (
              <Trans>Nothing kept yet.</Trans>
            )}
          </p>
        )
      )}
      <ul className="flex flex-col gap-1">
        {shown.map((moment) => (
          <MomentRow
            key={moment.id}
            moment={moment}
            time={format.format(moment.startedAt)}
            open={open === moment.id}
            onToggle={() => setOpen(open === moment.id ? null : moment.id)}
          />
        ))}
      </ul>
    </section>
  );
}

function MomentRow({
  moment,
  time,
  open,
  onToggle,
}: {
  moment: Moment;
  time: string;
  open: boolean;
  onToggle: () => void;
}) {
  const queryClient = useQueryClient();
  const remove = useMutation({
    mutationFn: async () => unwrap(await screenHistory.deleteMoment(moment.id)),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: [KEY] }),
  });
  const name = moment.title || moment.site || moment.app;
  return (
    <li className="border-border rounded-md border">
      <button
        type="button"
        aria-expanded={open}
        className="hover:bg-hover flex w-full flex-col gap-1 rounded-md px-3 py-2 text-left"
        onClick={onToggle}
      >
        <span className="flex w-full items-baseline justify-between gap-4">
          <span className="min-w-0 truncate text-sm">{name}</span>
          <span className="text-muted-foreground shrink-0 text-xs">{time}</span>
        </span>
        <span className="text-muted-foreground line-clamp-2 text-xs">
          {[moment.app, moment.site].filter(Boolean).join(" · ")}
          {moment.text && ` — ${moment.text}`}
        </span>
      </button>
      {open && (
        <div className="flex flex-col gap-2 px-3 pb-3">
          <MomentPicture id={moment.id} alt={name} />
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={remove.isPending}
            onClick={() => remove.mutate()}
          >
            <Trans>Delete</Trans>
          </Button>
          {remove.isError && (
            <p role="alert" className="text-destructive text-sm">
              {localizeExternalMessage(remove.error.message)}
            </p>
          )}
        </div>
      )}
    </li>
  );
}

function MomentPicture({ id, alt }: { id: number; alt: string }) {
  const picture = useQuery({
    queryKey: [KEY, "picture", id],
    queryFn: async () => unwrap(await screenHistory.memoryPicture(id)),
    gcTime: 0,
  });
  if (picture.isError)
    return (
      <p role="alert" className="text-destructive text-sm">
        {localizeExternalMessage(picture.error.message)}
      </p>
    );
  if (!picture.data) return null;
  return (
    <img
      src={picture.data}
      alt={alt}
      className="border-border w-full rounded-md border"
    />
  );
}

function DailyRecap() {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const daily = useConfigValue("screen_memory_daily_recap");
  const setDaily = useSetSettingValue("screen_memory_daily_recap");
  const chosen = useChosenLanguageModel({
    provider: useConfigValue("screen_memory_recap_provider"),
    model: useConfigValue("screen_memory_recap_model"),
  });
  const language = useConfigValue("ai_language") ?? "en";
  const [back, setBack] = useState(0);
  const now = new Date();
  const date = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() - back,
  );
  const day = dayOf(date);
  const kept = useQuery({
    queryKey: [KEY, "day", day.day],
    queryFn: async () =>
      unwrap(await screenHistory.memoryDay(day.day, day.from, day.until)),
  });
  const write = useMutation({
    mutationFn: async () => {
      if (chosen) await writeRecap(day, chosen, language);
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: [KEY, "day"] }),
  });
  const recap = kept.data?.recap;
  const empty = (kept.data?.moments.length ?? 0) === 0;

  return (
    <section className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-4">
        <h2 className="text-sm font-medium">
          <Trans>Daily recap</Trans>
        </h2>
        <div className="flex items-center gap-1">
          <Button
            variant="ghost"
            size="icon"
            aria-label={t`Previous day`}
            onClick={() => {
              write.reset();
              setBack(back + 1);
            }}
          >
            <CaretLeft size={14} />
          </Button>
          <span className="min-w-28 text-center text-sm">
            {new Intl.DateTimeFormat(i18n.locale, {
              dateStyle: "medium",
            }).format(date)}
          </span>
          <Button
            variant="ghost"
            size="icon"
            aria-label={t`Next day`}
            disabled={back === 0}
            onClick={() => {
              write.reset();
              setBack(back - 1);
            }}
          >
            <CaretRight size={14} />
          </Button>
        </div>
      </div>
      {recap && <MarkdownPreview>{recap.text}</MarkdownPreview>}
      {kept.isError && (
        <p role="alert" className="text-destructive text-sm">
          {localizeExternalMessage(kept.error.message)}
        </p>
      )}
      {kept.isSuccess && !recap && (
        <p className="text-muted-foreground text-sm">
          {empty ? (
            <Trans>Nothing was kept on this day.</Trans>
          ) : (
            <Trans>There is no recap of this day yet.</Trans>
          )}
        </p>
      )}
      <Button
        variant="outline"
        size="sm"
        className="self-start"
        disabled={!chosen || empty || write.isPending}
        onClick={() => write.mutate()}
      >
        {write.isPending ? (
          <Trans>Writing…</Trans>
        ) : recap ? (
          <Trans>Write it again</Trans>
        ) : (
          <Trans>Write a recap</Trans>
        )}
      </Button>
      {write.isError && (
        <p role="alert" className="text-destructive text-sm">
          {localizeExternalMessage(write.error.message)}
        </p>
      )}
      <ChosenModelSetting
        providerKey="screen_memory_recap_provider"
        modelKey="screen_memory_recap_model"
        title={<Trans>Model that writes recaps</Trans>}
        description={
          <Trans>From the providers you set up in Intelligence.</Trans>
        }
        cloud={
          <Trans>
            This model runs in the cloud: the text read on your screen that day
            is sent to its provider. Pictures are not.
          </Trans>
        }
        missing={<Trans>No recap is written until you choose a model.</Trans>}
      />
      <SettingSwitchRow
        id="screen-memory-daily-recap"
        title={<Trans>Write a recap every day</Trans>}
        description={
          <Trans>
            Writes yesterday's recap by itself while the screen memory is on.
          </Trans>
        }
        checked={daily}
        onChange={setDaily}
      />
    </section>
  );
}

function LeftOut() {
  const anyBrowser = useConfigValue("screen_memory_any_browser");
  const setAnyBrowser = useSetSettingValue("screen_memory_any_browser");
  return (
    <section className="flex flex-col gap-4">
      <ExclusionsForm
        setting="screen_history_exclusions"
        title={<Trans>What is left out</Trans>}
        description={
          <Trans>
            The screen memory and the replay never keep these apps and websites,
            nor those dictation never reads. Password managers are always left
            out.
          </Trans>
        }
        unreadable={
          <Trans>
            Your list of apps to leave out could not be read, so nothing is kept
            until you save it again.
          </Trans>
        }
        apps={<Trans>Leave out these apps</Trans>}
        websites={<Trans>Leave out these websites</Trans>}
      />
      <SettingSwitchRow
        id="screen-memory-any-browser"
        title={<Trans>Browsers that hide which windows are private</Trans>}
        description={
          <Trans>
            Some browsers, such as Safari and Chrome on a Mac, don't tell other
            apps which windows are private. They are left out unless you turn
            this on, and then their private windows are kept too. Websites are
            recognized by the window's title there.
          </Trans>
        }
        checked={anyBrowser}
        onChange={setAnyBrowser}
      />
    </section>
  );
}

function Limits() {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const days = useConfigValue("screen_memory_keep_days");
  const setDays = useSetSettingValue("screen_memory_keep_days");
  const size = useConfigValue("screen_memory_max_mb");
  const setSize = useSetSettingValue("screen_memory_max_mb");
  const usage = useMemoryUsage();
  const [confirming, setConfirming] = useState(false);
  const clear = useMutation({
    mutationFn: async () => unwrap(await screenHistory.deleteMemory()),
    onSuccess: () => {
      setConfirming(false);
      return queryClient.resetQueries({ queryKey: [KEY] });
    },
  });
  const number = (value: number) =>
    new Intl.NumberFormat(i18n.locale, { maximumFractionDigits: 1 }).format(
      value,
    );
  const used = number((usage.data?.bytes ?? 0) / 1024 / 1024);
  const moments = number(usage.data?.moments ?? 0);

  return (
    <section className="flex flex-col gap-4">
      <SettingRow
        id="screen-memory-keep-days"
        title={<Trans>Keep screen memory for</Trans>}
        description={<Trans>Older pictures and text are deleted.</Trans>}
      >
        {(labelProps) => (
          <Select
            value={String(days)}
            onValueChange={(next) => void setDays(Number(next))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {DAYS.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option === 1 ? t`1 day` : t`${option} days`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingRow
        id="screen-memory-max-size"
        title={<Trans>Use at most</Trans>}
        description={
          <Trans>Past this size, the oldest pictures are deleted first.</Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(size)}
            onValueChange={(next) => void setSize(Number(next))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {SIZES_MB.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option < 1024 ? `${option} MB` : `${option / 1024} GB`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>
            {moments} pictures, {used} MB on this computer.
          </Trans>
        </p>
        <Button
          variant="outline"
          size="sm"
          disabled={(usage.data?.moments ?? 0) === 0}
          onClick={() => setConfirming(true)}
        >
          <Trans>Delete everything</Trans>
        </Button>
      </div>
      <DestructiveConfirmationDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={<Trans>Delete the screen memory?</Trans>}
        description={
          clear.isError ? (
            localizeExternalMessage(clear.error.message)
          ) : (
            <Trans>
              Every picture, the text read in them and every recap are deleted
              from this computer. This cannot be undone.
            </Trans>
          )
        }
        confirmLabel={<Trans>Delete everything</Trans>}
        isPending={clear.isPending}
        onConfirm={() => clear.mutate()}
      />
    </section>
  );
}
