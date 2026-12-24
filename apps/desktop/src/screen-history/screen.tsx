import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import {
  commands as screenHistory,
  type Moment,
} from "@anlg/plugin-screen-history";
import { CaretLeft, CaretRight, Clock, Gear } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { SCREEN_MEMORY_QUERY_KEY as KEY, useMemoryUsage } from "./queries";
import { dayOf, writeRecap } from "./recap";
import { MemoryState } from "./state-line";
import { unwrap } from "./system";

import { useChosenLanguageModel } from "~/ai/hooks";
import { MarkdownPreview } from "~/chat/components/message/tool/shared";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { openSettingsPage } from "~/settings/links";
import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { EmptyState, Page, PageHeader } from "~/shared/ui/page";
import { SearchBox } from "~/shared/ui/search-box";

export function TabContentScreenMemory() {
  const enabled = useConfigValue("screen_memory_enabled");
  const setEnabled = useSetSettingValue("screen_memory_enabled");
  const holds = (useMemoryUsage().data?.moments ?? 0) > 0;

  return (
    <Page>
      <PageHeader title={<Trans>Screen memory</Trans>}>
        <Button
          variant="outline"
          onClick={() => openSettingsPage("capture", "memory")}
        >
          <Gear size={14} />
          <Trans>Settings</Trans>
        </Button>
      </PageHeader>
      {enabled ? <MemoryState /> : null}
      {enabled || holds ? (
        <>
          <MemorySearch />
          <DailyRecap />
        </>
      ) : (
        <EmptyState
          icon={Clock}
          title={<Trans>Find anything you saw on screen</Trans>}
          description={
            <Trans>
              Experimental. Every 10 seconds, takes a picture of the window in
              front and reads its text, so you can find it later. Both stay on
              this computer and are never synced. Locked screens, password
              managers and private windows are left out.
            </Trans>
          }
        >
          <Button onClick={() => setEnabled(true)}>
            <Trans>Turn on</Trans>
          </Button>
        </EmptyState>
      )}
    </Page>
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
      <SearchBox
        value={search}
        placeholder={t`Search text, apps, websites and titles`}
        onChange={setSearch}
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
      {chosen ? null : (
        <p className="text-muted-foreground text-sm">
          <Trans>No recap is written until you choose a model.</Trans>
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
    </section>
  );
}
