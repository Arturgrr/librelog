import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueries } from "@tanstack/react-query";

import { commands as serverCommands } from "@anlg/plugin-server";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { cn, safeParseDate } from "@anlg/utils";

import { formatRelativeToNow } from "~/i18n/format";
import {
  previewFromBody,
  restoreSessionDocumentBody,
  useSessionConflicts,
  useSessionDocumentVersions,
} from "~/session/queries";
import { unwrap, useConnections } from "~/settings/servers/api";
import { useNoteSpace } from "~/spaces/queries";

export function VersionHistoryDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { i18n, t } = useLingui();
  const conflicts = useSessionConflicts(sessionId);
  const versions = useSessionDocumentVersions(sessionId);
  const serverVersions = useServerVersions(sessionId, open);

  const restoreMutation = useMutation({
    mutationFn: (entry: { body: string; bodyFormat: string }) =>
      restoreSessionDocumentBody({ sessionId, ...entry }),
    onSuccess: () => onOpenChange(false),
  });

  const entries = [
    ...conflicts
      .filter((conflict) => conflict.field === "body")
      .map((conflict) => ({
        id: conflict.id,
        label: t`Other device's version`,
        at:
          conflict.editedAtMs ??
          safeParseDate(conflict.createdAt)?.getTime() ??
          0,
        body: conflict.value,
        bodyFormat: conflict.bodyFormat,
      })),
    ...versions.map((version) => ({
      id: version.id,
      label: version.source === "sync" ? t`Synced` : t`This device`,
      at: safeParseDate(version.createdAt)?.getTime() ?? 0,
      body: version.body,
      bodyFormat: version.bodyFormat,
    })),
    ...serverVersions.map((version) => ({
      ...version,
      label: t`On ${version.server}`,
    })),
  ].sort((a, b) => b.at - a.at);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[min(560px,calc(100vh-80px))] w-full max-w-lg flex-col gap-4 overflow-hidden">
        <DialogHeader>
          <DialogTitle className="text-base">
            <Trans>Version history</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>Earlier versions of this note, newest first.</Trans>
          </DialogDescription>
        </DialogHeader>

        {entries.length === 0 ? (
          <p className="text-muted-foreground py-6 text-center text-xs">
            <Trans>No earlier versions yet.</Trans>
          </p>
        ) : (
          <ol className="divide-border/60 scrollbar-soft min-h-0 flex-1 divide-y overflow-y-auto">
            {entries.map((entry) => {
              const preview = previewFromBody(entry.body, entry.bodyFormat);
              return (
                <li
                  key={entry.id}
                  className="flex items-start justify-between gap-3 py-3"
                >
                  <div className="min-w-0">
                    <p className="text-xs font-medium">{entry.label}</p>
                    <p className="text-muted-foreground mt-0.5 text-[11px]">
                      {entry.at > 0
                        ? formatRelativeToNow(new Date(entry.at), i18n.locale)
                        : null}
                    </p>
                    <p
                      className={cn([
                        "text-muted-foreground mt-1 text-xs leading-5",
                        "line-clamp-3 break-words",
                      ])}
                    >
                      {preview || <Trans>Empty note</Trans>}
                    </p>
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={restoreMutation.isPending}
                    onClick={() =>
                      restoreMutation.mutate({
                        body: entry.body,
                        bodyFormat: entry.bodyFormat,
                      })
                    }
                  >
                    <Trans>Restore</Trans>
                  </Button>
                </li>
              );
            })}
          </ol>
        )}

        {restoreMutation.error && (
          <p className="text-danger text-xs">{restoreMutation.error.message}</p>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** The versions each server this note syncs with keeps of it. */
function useServerVersions(sessionId: string, enabled: boolean) {
  const { data: connections = [] } = useConnections();
  const space = useNoteSpace(sessionId);
  const team = space?.team ?? null;
  // A company's note has its versions on that company's server only.
  const syncing = !space
    ? []
    : connections.filter((connection) =>
        space.spaceId
          ? connection.id === team?.connectionId
          : connection.spaceId,
      );
  const results = useQueries({
    queries: syncing.map((connection) => ({
      queryKey: [
        "servers",
        connection.id,
        "versions",
        team?.spaceId,
        sessionId,
      ],
      queryFn: async () =>
        unwrap(
          await serverCommands.rowVersions(
            connection.id,
            "session_documents",
            sessionId,
            team?.spaceId ?? null,
          ),
        ),
      enabled,
      retry: false,
    })),
  });
  return syncing.flatMap((connection, index) =>
    (results[index]?.data ?? []).flatMap((version) => {
      const row = version.row as {
        body?: unknown;
        body_format?: unknown;
      } | null;
      if (version.deleted || typeof row?.body !== "string") return [];
      return [
        {
          id: `${connection.id}:${version.seq}`,
          server: connection.name,
          at: version.createdAt,
          body: row.body,
          bodyFormat:
            typeof row.body_format === "string"
              ? row.body_format
              : "prosemirror_json",
        },
      ];
    }),
  );
}
