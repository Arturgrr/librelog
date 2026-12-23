import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import {
  CalendarBlank,
  Folder,
  FunnelSimple,
  Hash,
  NotePencil,
  X,
} from "@anlg/ui/components/icons";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { cn } from "@anlg/utils";

import {
  type QuestionScope,
  rangeOfLastDays,
  updateQuestionScope,
  useQuestionScope,
} from "./scope";

import { liveQueryClient } from "~/db";
import { useFolderPaths } from "~/session/queries/folders";
import { useTagTree } from "~/tags/queries";

const MEETINGS_SQL = `
  SELECT id, title FROM sessions
  WHERE deleted_at IS NULL AND sensitive = 0 AND title LIKE ?
  ORDER BY COALESCE(NULLIF(started_at, ''), created_at) DESC
  LIMIT 8
`;

function Chip({
  icon,
  label,
  onRemove,
}: {
  icon: React.ReactNode;
  label: string;
  onRemove: () => void;
}) {
  const { t } = useLingui();
  return (
    <span
      className={cn([
        "bg-muted text-foreground inline-flex max-w-48 items-center gap-1 rounded-md py-0.5 pr-0.5 pl-1.5 text-xs",
      ])}
    >
      {icon}
      <span className="truncate">{label}</span>
      <button
        type="button"
        aria-label={t`Remove ${label} from the scope`}
        onClick={onRemove}
        className="hover:bg-hover text-icon-muted rounded p-0.5"
      >
        <X size={12} />
      </button>
    </span>
  );
}

function dayInput(iso: string | undefined, end = false) {
  if (!iso) return "";
  const date = new Date(iso);
  if (end) date.setDate(date.getDate() - 1);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function startOfDay(value: string, plusDays = 0) {
  const [year, month, day] = value.split("-").map(Number);
  return new Date(year, month - 1, day + plusDays).toISOString();
}

function ScopePicker({ scope }: { scope: QuestionScope }) {
  const { t } = useLingui();
  const [query, setQuery] = useState("");
  const folders = useFolderPaths();
  const tags = useTagTree();
  const meetings = useQuery({
    queryKey: ["chat-scope-meetings", query],
    queryFn: () =>
      liveQueryClient.execute<{ id: string; title: string }>(MEETINGS_SQL, [
        `%${query}%`,
      ]),
  });
  const chosen = new Set(scope.meetings.map((meeting) => meeting.id));
  const setRange = (range: QuestionScope["range"]) =>
    updateQuestionScope((current) => ({ ...current, range }));
  const presets = [
    { days: 7, label: t`Last 7 days` },
    { days: 30, label: t`Last 30 days` },
    { days: 90, label: t`Last 90 days` },
  ];

  return (
    <div className="flex flex-col gap-3 text-sm">
      <section className="flex flex-col gap-1.5">
        <p className="text-muted-foreground text-xs font-medium">
          <Trans>Time range</Trans>
        </p>
        <div className="flex flex-wrap gap-1">
          {presets.map((preset) => (
            <button
              key={preset.days}
              type="button"
              className="hover:bg-hover rounded-md border px-2 py-0.5 text-xs"
              onClick={() => setRange(rangeOfLastDays(preset.days))}
            >
              {preset.label}
            </button>
          ))}
        </div>
        <div className="flex items-center gap-1 text-xs">
          <input
            type="date"
            aria-label={t`From`}
            className="rounded-md border px-1 py-0.5"
            value={dayInput(scope.range?.from)}
            onChange={(event) => {
              if (!event.target.value) return setRange(null);
              setRange({
                from: startOfDay(event.target.value),
                to: scope.range?.to ?? rangeOfLastDays(0).to,
              });
            }}
          />
          <span>–</span>
          <input
            type="date"
            aria-label={t`To`}
            className="rounded-md border px-1 py-0.5"
            value={dayInput(scope.range?.to, true)}
            onChange={(event) => {
              if (!event.target.value) return setRange(null);
              setRange({
                from: scope.range?.from ?? new Date(0).toISOString(),
                to: startOfDay(event.target.value, 1),
              });
            }}
          />
        </div>
      </section>
      {folders.length > 0 ? (
        <CheckList
          title={<Trans>Folders</Trans>}
          options={folders}
          chosen={scope.folders}
          onChange={(folders) =>
            updateQuestionScope((current) => ({ ...current, folders }))
          }
        />
      ) : null}
      {tags.length > 0 ? (
        <CheckList
          title={<Trans>Tags</Trans>}
          options={tags.map(({ path }) => path)}
          chosen={scope.tags}
          onChange={(tags) =>
            updateQuestionScope((current) => ({ ...current, tags }))
          }
        />
      ) : null}
      <section className="flex flex-col gap-1">
        <p className="text-muted-foreground text-xs font-medium">
          <Trans>Meetings</Trans>
        </p>
        <input
          type="search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={t`Search meetings`}
          className="rounded-md border px-2 py-1 text-xs"
        />
        <div className="flex max-h-36 flex-col overflow-y-auto">
          {(meetings.data ?? []).map((meeting) => (
            <label
              key={meeting.id}
              className="hover:bg-hover flex items-center gap-2 rounded px-1 py-0.5"
            >
              <input
                type="checkbox"
                checked={chosen.has(meeting.id)}
                onChange={(event) =>
                  updateQuestionScope((current) => ({
                    ...current,
                    meetings: event.target.checked
                      ? [...current.meetings, meeting]
                      : current.meetings.filter(
                          (item) => item.id !== meeting.id,
                        ),
                  }))
                }
              />
              <span className="truncate">{meeting.title || t`Untitled`}</span>
            </label>
          ))}
        </div>
      </section>
    </div>
  );
}

function CheckList({
  title,
  options,
  chosen,
  onChange,
}: {
  title: React.ReactNode;
  options: string[];
  chosen: string[];
  onChange: (chosen: string[]) => void;
}) {
  return (
    <section className="flex flex-col gap-1">
      <p className="text-muted-foreground text-xs font-medium">{title}</p>
      <div className="flex max-h-28 flex-col overflow-y-auto">
        {options.map((option) => (
          <label
            key={option}
            className="hover:bg-hover flex items-center gap-2 rounded px-1 py-0.5"
          >
            <input
              type="checkbox"
              checked={chosen.includes(option)}
              onChange={(event) =>
                onChange(
                  event.target.checked
                    ? [...chosen, option]
                    : chosen.filter((item) => item !== option),
                )
              }
            />
            <span className="truncate">{option}</span>
          </label>
        ))}
      </div>
    </section>
  );
}

/**
 * The meetings, folders, tags and time range the next chat questions are limited
 * to, as removable chips, and the picker that adds them.
 */
export function QuestionScopeBar() {
  const { t, i18n } = useLingui();
  const scope = useQuestionScope((state) => state.scope);
  const formatDay = (iso: string, end = false) => {
    const date = new Date(iso);
    if (end) date.setDate(date.getDate() - 1);
    return i18n.date(date, { month: "short", day: "numeric" });
  };

  return (
    <div className="flex flex-wrap items-center gap-1 px-1 pb-1">
      <Popover>
        <PopoverTrigger asChild>
          <button
            type="button"
            className={cn([
              "text-muted-foreground hover:bg-hover hover:text-foreground inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-xs",
            ])}
          >
            <FunnelSimple size={12} />
            <Trans>Limit to…</Trans>
          </button>
        </PopoverTrigger>
        <PopoverContent align="start" className="w-80">
          <ScopePicker scope={scope} />
        </PopoverContent>
      </Popover>
      {scope.range ? (
        <Chip
          icon={<CalendarBlank size={12} />}
          label={t`${formatDay(scope.range.from)} – ${formatDay(scope.range.to, true)}`}
          onRemove={() =>
            updateQuestionScope((current) => ({ ...current, range: null }))
          }
        />
      ) : null}
      {scope.folders.map((path) => (
        <Chip
          key={path}
          icon={<Folder size={12} />}
          label={path}
          onRemove={() =>
            updateQuestionScope((current) => ({
              ...current,
              folders: current.folders.filter((folder) => folder !== path),
            }))
          }
        />
      ))}
      {scope.tags.map((tag) => (
        <Chip
          key={tag}
          icon={<Hash size={12} />}
          label={tag}
          onRemove={() =>
            updateQuestionScope((current) => ({
              ...current,
              tags: current.tags.filter((item) => item !== tag),
            }))
          }
        />
      ))}
      {scope.meetings.map((meeting) => (
        <Chip
          key={meeting.id}
          icon={<NotePencil size={12} />}
          label={meeting.title || t`Untitled`}
          onRemove={() =>
            updateQuestionScope((current) => ({
              ...current,
              meetings: current.meetings.filter(
                (item) => item.id !== meeting.id,
              ),
            }))
          }
        />
      ))}
    </div>
  );
}
