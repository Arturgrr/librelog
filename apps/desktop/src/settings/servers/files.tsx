import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { ask, open as pickFile } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import type {
  Audience,
  Connection,
  FileInfo,
  ViewLink,
} from "@anlg/plugin-server";
import { File, Trash, UploadSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  formatBytes,
  formatDate,
  serverKey,
  serverRequest,
  useConnections,
} from "./api";
import { KindIcon } from "./kind-icon";
import {
  copyPublicationLink,
  publicationKind,
  publishUploaded,
} from "./publish";
import { useAllSpaces } from "./spaces";
import { DataTable, StatusBadge } from "./ui";
import { MEDIA_EXTENSIONS, requireUploadTarget, sendCapture } from "./upload";

type Entry = { connection: Connection; file: FileInfo };

const KEPT: FileInfo["kind"][] = ["capture", "audio", "attachment"];

/** What this account keeps on its servers: private until shared as a link. */
export function ServerFiles() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { data: connections = [] } = useConnections();
  const [sharing, setSharing] = useState<Entry | null>(null);
  const results = useQueries({
    queries: connections.map((connection) => ({
      queryKey: serverKey(connection.id, "/v1/files"),
      queryFn: () =>
        serverRequest<FileInfo[]>(connection.id, "GET", "/v1/files"),
    })),
  });
  const entries: Entry[] = connections
    .flatMap((connection, index) =>
      (results[index]?.data ?? [])
        .filter((file) => KEPT.includes(file.kind))
        .map((file) => ({ connection, file })),
    )
    .sort((a, b) => b.file.createdAt - a.file.createdAt);
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: ["servers"] });
  const onError = (error: Error) => {
    toast.error(error.message);
  };
  const send = useMutation({
    mutationFn: async () => {
      const paths = await pickFile({
        multiple: true,
        directory: false,
        filters: [
          {
            name: t`Images, videos and recordings`,
            extensions: MEDIA_EXTENSIONS,
          },
        ],
      });
      if (!paths || paths.length === 0) return 0;
      const target = await requireUploadTarget();
      for (const path of paths) await sendCapture(target, path);
      return paths.length;
    },
    onSuccess: (count) => {
      if (count > 0) toast.success(t`Sent. Only you can open it for now.`);
    },
    onSettled: refresh,
    onError,
  });
  const open = useMutation({
    mutationFn: async ({ connection, file }: Entry) => {
      const link = await serverRequest<ViewLink>(
        connection.id,
        "GET",
        `/v1/files/${file.id}/link`,
      );
      await opener.openUrl(link.url, null);
    },
    onError,
  });
  const remove = useMutation({
    mutationFn: ({ connection, file }: Entry) =>
      serverRequest(connection.id, "DELETE", `/v1/files/${file.id}`),
    onSuccess: refresh,
    onError,
  });

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>
            Recordings and captures are private: only you, signed in, open them.
            Share one to give it a link. Agents never see these files, only
            annotations.
          </Trans>
        </p>
        <Button
          className="shrink-0"
          disabled={send.isPending}
          onClick={() => send.mutate()}
        >
          <UploadSimple className="size-3.5" />
          {send.isPending ? <Trans>Sending…</Trans> : <Trans>Send files</Trans>}
        </Button>
      </div>
      <DataTable
        head={[t`File`, t`Size`, t`Sent`, ""]}
        empty={
          <Trans>
            Nothing on the server yet. Send a file, or turn on sending captures
            in Settings → Capture and meeting recordings in Settings → Spaces.
          </Trans>
        }
        rows={entries.map((entry) => {
          const { connection, file } = entry;
          const kind = publicationKind(file.mime);
          return {
            key: `${connection.id}:${file.id}`,
            cells: [
              <span className="flex items-center gap-2">
                {kind ? (
                  <KindIcon kind={kind} />
                ) : (
                  <span className="bg-layer-2 flex size-8 shrink-0 items-center justify-center rounded">
                    <File className="size-4" />
                  </span>
                )}
                <span className="flex min-w-0 flex-col">
                  <span className="truncate font-medium">{file.name}</span>
                  {connections.length > 1 && (
                    <span className="text-muted-foreground text-xs">
                      {connection.name}
                    </span>
                  )}
                </span>
              </span>,
              formatBytes(file.sizeBytes),
              formatDate(file.createdAt),
              file.status !== "ready" ? (
                <StatusBadge tone="neutral">
                  <Trans>Uploading</Trans>
                </StatusBadge>
              ) : (
                <div className="flex justify-end gap-1">
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={open.isPending}
                    onClick={() => open.mutate(entry)}
                  >
                    <Trans>Open</Trans>
                  </Button>
                  {kind && (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setSharing(entry)}
                    >
                      <Trans>Share</Trans>
                    </Button>
                  )}
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t`Delete ${file.name}`}
                    onClick={async () => {
                      if (
                        await ask(t`Delete ${file.name} from the server?`, {
                          kind: "warning",
                        })
                      )
                        remove.mutate(entry);
                    }}
                  >
                    <Trash className="size-3.5" />
                  </Button>
                </div>
              ),
            ],
          };
        })}
      />
      {sharing && (
        <ShareDialog
          entry={sharing}
          onClose={() => setSharing(null)}
          onShared={refresh}
        />
      )}
    </div>
  );
}

function ShareDialog({
  entry: { connection, file },
  onClose,
  onShared,
}: {
  entry: Entry;
  onClose: () => void;
  onShared: () => void;
}) {
  const { t } = useLingui();
  const { spaces } = useAllSpaces();
  const options = spaces.filter(
    (entry) => entry.connection.id === connection.id && entry.space.team,
  );
  const [who, setWho] = useState("anyone");
  const share = useMutation({
    mutationFn: async () => {
      const audience: Audience = who === "anyone" ? "anyone" : "members";
      return publishUploaded(
        connection.id,
        file,
        audience,
        audience === "members" ? who : null,
      );
    },
    onSuccess: async (publication) => {
      onShared();
      onClose();
      await copyPublicationLink(publication);
    },
    onError: (error) => toast.error(error.message),
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle>
            <Trans>Share {file.name}</Trans>
          </DialogTitle>
          <DialogDescription>
            {who === "anyone" ? (
              <Trans>
                Anyone with the link opens it, without signing in. You can add a
                password or revoke it later.
              </Trans>
            ) : (
              <Trans>
                Only members of this space open it, signed in to Librelog.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>
        <Select value={who} onValueChange={setWho}>
          <SelectTrigger className="h-7" aria-label={t`Who can open it`}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="anyone">{t`Anyone with the link`}</SelectItem>
            {options.map(({ space }) => (
              <SelectItem key={space.id} value={space.id}>
                {t`Members of ${space.name}`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            <Trans>Cancel</Trans>
          </Button>
          <Button disabled={share.isPending} onClick={() => share.mutate()}>
            <Trans>Create and copy link</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
