import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { tempDir, join } from "@tauri-apps/api/path";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import { CalendarBlank, EnvelopeSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  ToolCard,
  ToolCardBody,
  ToolCardFooterError,
  ToolCardHeader,
  useToolState,
} from "./shared";

import {
  buildIcs,
  buildMailtoUrl,
  type EmailDraft,
  parseEventDraft,
} from "~/chat/drafts";
import { parseMcpObjectOutput } from "~/chat/mcp/mcp-output-parser";

type DraftPart = {
  toolCallId: string;
  state: string;
  // deno-lint-ignore no-explicit-any
  input?: Record<string, any>;
  output?: unknown;
  errorText?: unknown;
};

function outputError(part: DraftPart): string | null {
  if (part.state === "output-error") return String(part.errorText ?? "");
  const output = parseMcpObjectOutput<{ status?: string; message?: string }>(
    part.output,
  );
  return output?.status === "error" ? (output.message ?? "") : null;
}

const strings = (value: unknown): string[] =>
  Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : [];

const unwrap = <T,>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
) => {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
};

export function ToolDraftEmail({ part }: { part: DraftPart }) {
  const { t } = useLingui();
  const { running, done } = useToolState(part);
  const error = outputError(part);
  const draft: EmailDraft = {
    to: strings(part.input?.to),
    cc: strings(part.input?.cc),
    subject: String(part.input?.subject ?? ""),
    body: String(part.input?.body ?? ""),
  };
  const open = useMutation({
    mutationFn: async () => {
      const { url, truncated } = buildMailtoUrl(draft);
      if (truncated) await navigator.clipboard.writeText(draft.body);
      unwrap(await openerCommands.openUrl(url, null));
      return truncated;
    },
    onSuccess: (truncated) => {
      if (truncated) {
        toast.info(t`The email is too long to open whole`, {
          description: t`Its full text is on the clipboard. Paste it over the shortened body.`,
          duration: 8_000,
        });
      }
    },
    onError: (cause) => {
      toast.error(t`Could not open your mail app`, {
        description: cause instanceof Error ? cause.message : String(cause),
      });
    },
  });
  const copy = useMutation({
    mutationFn: () =>
      navigator.clipboard.writeText(
        draft.subject ? `${draft.subject}\n\n${draft.body}` : draft.body,
      ),
    onSuccess: () => toast.success(t`Email copied`),
  });

  return (
    <ToolCard failed={error !== null}>
      <ToolCardHeader
        icon={<EnvelopeSimple />}
        running={running}
        failed={error !== null}
        done={done}
        label={running ? t`Drafting email…` : t`Email draft`}
      />
      {!running && error === null && (
        <ToolCardBody>
          <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-[13px]">
            {draft.to!.length > 0 && (
              <>
                <dt className="text-muted-foreground">
                  <Trans>To</Trans>
                </dt>
                <dd className="truncate">{draft.to!.join(", ")}</dd>
              </>
            )}
            {draft.cc!.length > 0 && (
              <>
                <dt className="text-muted-foreground">
                  <Trans>Cc</Trans>
                </dt>
                <dd className="truncate">{draft.cc!.join(", ")}</dd>
              </>
            )}
            <dt className="text-muted-foreground">
              <Trans>Subject</Trans>
            </dt>
            <dd className="font-medium">{draft.subject}</dd>
          </dl>
          <p className="max-h-64 overflow-y-auto text-[13px] whitespace-pre-wrap">
            {draft.body}
          </p>
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => copy.mutate()}
            >
              <Trans>Copy</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={open.isPending}
              onClick={() => open.mutate()}
            >
              <Trans>Open in Mail</Trans>
            </Button>
          </div>
        </ToolCardBody>
      )}
      {error !== null && error && <ToolCardFooterError text={error} />}
    </ToolCard>
  );
}

export function ToolDraftCalendarEvent({ part }: { part: DraftPart }) {
  const { t, i18n } = useLingui();
  const { running, done } = useToolState(part);
  const parsed = parseEventDraft({
    title: String(part.input?.title ?? ""),
    start: String(part.input?.start ?? ""),
    durationMinutes:
      typeof part.input?.durationMinutes === "number"
        ? part.input.durationMinutes
        : undefined,
    description:
      typeof part.input?.description === "string"
        ? part.input.description
        : undefined,
    location:
      typeof part.input?.location === "string"
        ? part.input.location
        : undefined,
    attendees: strings(part.input?.attendees),
  });
  const error = outputError(part) ?? ("error" in parsed ? parsed.error : null);
  const event = "event" in parsed ? parsed.event : null;
  const fileName = `${(event?.title ?? "event").replace(/[\\/:*?"<>|]+/g, " ").trim() || "event"}.ics`;

  const addToCalendar = useMutation({
    mutationFn: async () => {
      if (!event) return;
      const path = await join(await tempDir(), fileName);
      unwrap(await fs2Commands.writeTextFile(path, buildIcs(event)));
      unwrap(await openerCommands.openPath(path, null));
    },
    onError: (cause) => {
      toast.error(t`Could not open your calendar app`, {
        description: cause instanceof Error ? cause.message : String(cause),
      });
    },
  });
  const saveFile = useMutation({
    mutationFn: async () => {
      if (!event) return;
      const path = await save({
        defaultPath: fileName,
        filters: [{ name: "iCalendar", extensions: ["ics"] }],
      });
      if (!path) return;
      unwrap(await fs2Commands.writeTextFile(path, buildIcs(event)));
    },
    onError: (cause) => {
      toast.error(t`Could not save the event`, {
        description: cause instanceof Error ? cause.message : String(cause),
      });
    },
  });

  return (
    <ToolCard failed={!running && error !== null}>
      <ToolCardHeader
        icon={<CalendarBlank />}
        running={running}
        failed={!running && error !== null}
        done={done}
        label={running ? t`Drafting event…` : t`Event draft`}
      />
      {!running && event && error === null && (
        <ToolCardBody>
          <div className="flex flex-col gap-0.5 text-[13px]">
            <span className="font-medium">{event.title}</span>
            <span className="text-muted-foreground">
              {i18n.date(event.start, {
                dateStyle: "full",
                timeStyle: "short",
              })}
              {" – "}
              {i18n.date(event.end, { timeStyle: "short" })}
            </span>
            {event.location && (
              <span className="text-muted-foreground">{event.location}</span>
            )}
            {event.attendees && event.attendees.length > 0 && (
              <span className="text-muted-foreground truncate">
                {event.attendees.join(", ")}
              </span>
            )}
          </div>
          {event.description && (
            <p className="max-h-40 overflow-y-auto text-[13px] whitespace-pre-wrap">
              {event.description}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={saveFile.isPending}
              onClick={() => saveFile.mutate()}
            >
              <Trans>Save .ics…</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={addToCalendar.isPending}
              onClick={() => addToCalendar.mutate()}
            >
              <Trans>Add to calendar</Trans>
            </Button>
          </div>
        </ToolCardBody>
      )}
      {!running && error && <ToolCardFooterError text={error} />}
    </ToolCard>
  );
}
