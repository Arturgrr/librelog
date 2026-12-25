import { t } from "@lingui/core/macro";
import { useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";

import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";
import { commands as opener } from "@anlg/plugin-opener2";
import { ArrowSquareOut, FolderOpen, Trash } from "@anlg/ui/components/icons";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import {
  type MeetingCapture,
  meetingCaptureLabel,
  removeMeetingCapture,
  useMeetingCaptures,
} from "~/capture/meeting-captures";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { sessionAttachmentPathsQueryKey } from "~/session/hooks/useAttachmentResolver";
import { IconButton } from "~/shared/ui/icon-button";

/** What was attached to the meeting from the capture cards. */
export function MeetingCaptures({ sessionId }: { sessionId: string }) {
  const records = useMeetingCaptures(sessionId);
  const { data: paths } = useQuery({
    queryKey: [
      ...sessionAttachmentPathsQueryKey(sessionId),
      "meeting-captures",
      records.map((record) => record.attachmentId).join(","),
    ],
    enabled: records.length > 0,
    queryFn: async () => {
      const result = await fsSyncCommands.attachmentList(sessionId);
      if (result.status === "error") throw new Error(result.error);
      return new Map(
        result.data.map(({ attachmentId, path }) => [attachmentId, path]),
      );
    },
  });

  if (records.length === 0) return null;

  return (
    <section
      aria-label={t`Captures`}
      className="border-border/70 bg-muted/30 mx-auto mt-4 mb-6 w-full max-w-3xl rounded-xl border px-3 py-2.5"
      onClick={(event) => event.stopPropagation()}
    >
      <h2 className="text-muted-foreground mb-2 text-xs font-medium">
        {t`Captures`}
      </h2>
      <div className="grid grid-cols-2 gap-3">
        {records.map((record) => (
          <CaptureTile
            key={record.id}
            sessionId={sessionId}
            record={record}
            path={paths?.get(record.attachmentId)}
          />
        ))}
      </div>
    </section>
  );
}

function CaptureTile({
  sessionId,
  record,
  path,
}: {
  sessionId: string;
  record: MeetingCapture;
  path: string | undefined;
}) {
  const { i18n } = useLingui();
  const label = meetingCaptureLabel(record.kind);
  const time = new Date(record.capturedAt).toLocaleTimeString(i18n.locale, {
    hour: "numeric",
    minute: "2-digit",
  });
  const action = useMutation({
    mutationFn: async (kind: "open" | "show" | "remove") => {
      if (kind === "remove") return removeMeetingCapture(sessionId, record);
      if (!path) return;
      const result =
        kind === "open"
          ? await opener.openPath(path, null)
          : await opener.revealItemInDir(path);
      if (result.status === "error") throw new Error(result.error);
    },
    onError: (error) => toast.error(localizeExternalMessage(error.message)),
  });

  return (
    <figure className="group flex min-w-0 flex-col gap-1">
      <div className="bg-muted flex aspect-video items-center justify-center overflow-hidden rounded-md">
        {!path ? null : record.kind === "video" ? (
          <video
            controls
            playsInline
            preload="metadata"
            src={convertFileSrc(path)}
            aria-label={label}
            className="h-full w-full object-contain"
          />
        ) : (
          <img
            src={convertFileSrc(path)}
            alt={`${label} · ${time}`}
            draggable={false}
            className="h-full w-full object-contain"
          />
        )}
      </div>
      <figcaption className="text-muted-foreground flex min-h-7 items-center gap-1 text-xs">
        <span className="min-w-0 flex-1 truncate">
          {label} · {time}
        </span>
        <span
          className={cn([
            "flex shrink-0 opacity-0 transition-opacity",
            "group-focus-within:opacity-100 group-hover:opacity-100",
          ])}
        >
          <IconButton
            label={t`Open`}
            disabled={!path}
            onClick={() => action.mutate("open")}
          >
            <ArrowSquareOut className="size-4" />
          </IconButton>
          <IconButton
            label={t`Show in folder`}
            disabled={!path}
            onClick={() => action.mutate("show")}
          >
            <FolderOpen className="size-4" />
          </IconButton>
          <IconButton
            label={t`Remove from the meeting`}
            disabled={action.isPending}
            onClick={() => action.mutate("remove")}
          >
            <Trash className="size-4" />
          </IconButton>
        </span>
      </figcaption>
      {record.narration ? (
        <p className="text-foreground line-clamp-4 text-xs whitespace-pre-line select-text">
          {record.narration}
        </p>
      ) : null}
    </figure>
  );
}
