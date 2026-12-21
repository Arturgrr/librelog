import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands,
  type Connection,
  events,
  type ServerCopied,
  type ServerCopying,
} from "@anlg/plugin-server";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { unwrap, useConnections } from "./api";
import { Meter, ServerSection } from "./ui";

/** Copies this account to another connected server, such as Cloud to home. */
export function MoveServer({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { data: connections = [] } = useConnections();
  const others = connections.filter((other) => other.id !== connection.id);
  const [chosen, setChosen] = useState<string | null>(null);
  const [progress, setProgress] = useState<ServerCopying | null>(null);
  const target = others.find((other) => other.id === chosen) ?? others[0];
  useMountEffect(() => {
    const listening = events.serverCopying.listen(({ payload }) =>
      setProgress(payload),
    );
    return () => void listening.then((stop) => stop());
  });
  const copy = useMutation({
    mutationFn: async () =>
      unwrap(await commands.copyServer(connection.id, target!.id)),
    onSettled: () => {
      setProgress(null);
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
    },
    onError: (error) => toast.error(error.message),
  });
  const stepLabel: Record<string, string> = {
    notes: t`Notes`,
    files: t`Files`,
    annotations: t`Annotations`,
  };

  return (
    <ServerSection
      title={<Trans>Move to another server</Trans>}
      description={
        <Trans>
          Copies the spaces you own, with their notes, files and annotations, to
          another server you connected. Nothing is deleted here, and running it
          again copies only what is missing. Published links stay on this
          server, because their addresses belong to it.
        </Trans>
      }
    >
      {!target ? (
        <p className="text-muted-foreground text-sm">
          <Trans>Connect the other server in Settings → Servers first.</Trans>
        </p>
      ) : (
        <div className="flex items-center gap-2">
          <Select
            value={target.id}
            onValueChange={setChosen}
            disabled={copy.isPending}
          >
            <SelectTrigger className="h-7 w-48" aria-label={t`Server`}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {others.map((other) => (
                <SelectItem key={other.id} value={other.id}>
                  {other.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button
            variant="outline"
            disabled={copy.isPending}
            onClick={() => copy.mutate()}
          >
            {copy.isPending ? <Trans>Copying…</Trans> : <Trans>Copy</Trans>}
          </Button>
        </div>
      )}
      {copy.isPending && progress && (
        <div className="flex flex-col gap-1" role="status">
          <Meter value={progress.done} max={progress.total} />
          <span className="text-muted-foreground text-xs">
            {stepLabel[progress.step] ?? progress.step} · {progress.done + 1} /{" "}
            {progress.total} · {progress.name}
          </span>
        </div>
      )}
      {copy.data && target && (
        <Copied
          copied={copy.data}
          target={target}
          syncing={!!connection.spaceId}
        />
      )}
    </ServerSection>
  );
}

function Copied({
  copied,
  target,
  syncing,
}: {
  copied: ServerCopied;
  target: Connection;
  syncing: boolean;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const change = useMutation({
    mutationFn: async () => {
      await unwrap(await commands.bindSpace(target.id, copied.spaceId, null));
      await unwrap(await commands.syncNow(target.id));
    },
    onSuccess: () =>
      toast.success(t`This computer now syncs with ${target.name}`),
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["servers"] }),
    onError: (error) => toast.error(error.message),
  });
  return (
    <div className="flex flex-col gap-2 text-sm">
      <p>
        <Trans>
          Copied {copied.notes} notes and records, {copied.files} files and{" "}
          {copied.annotations} annotations.
        </Trans>
      </p>
      {copied.problems.length > 0 && (
        <ul className="text-danger list-disc pl-4 text-xs">
          {copied.problems.map((problem) => (
            <li key={problem}>{problem}</li>
          ))}
        </ul>
      )}
      {copied.spaceId && syncing && (
        <Button
          className="self-start"
          disabled={change.isPending}
          onClick={() => change.mutate()}
        >
          <Trans>Sync this computer with {target.name} from now on</Trans>
        </Button>
      )}
    </div>
  );
}
