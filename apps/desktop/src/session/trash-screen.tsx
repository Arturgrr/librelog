import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import type { TrashedSession } from "@anlg/plugin-session";
import { Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import {
  deleteTrashedSessionForever,
  emptyTrash,
  listTrashedSessions,
  restoreTrashedSession,
  TRASH_QUERY_KEY,
  trashDaysLeft,
} from "~/session/trash";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { EmptyState, Page, PageHeader } from "~/shared/ui/page";

export function TabContentTrash() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const {
    data: sessions = [],
    isLoading,
    error,
  } = useQuery({
    queryKey: TRASH_QUERY_KEY,
    queryFn: listTrashedSessions,
  });
  const [confirmEmpty, setConfirmEmpty] = useState(false);
  const empty = useMutation({
    mutationFn: emptyTrash,
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: TRASH_QUERY_KEY }),
  });

  return (
    <Page>
      <PageHeader
        title={<Trans>Trash</Trans>}
        description={
          <Trans>
            Deleted notes stay here with their recordings for 30 days, then they
            are deleted for good.
          </Trans>
        }
      >
        {sessions.length > 0 && (
          <Button
            type="button"
            variant="outline"
            disabled={empty.isPending}
            onClick={() => setConfirmEmpty(true)}
          >
            <Trans>Empty Trash</Trans>
          </Button>
        )}
      </PageHeader>
      {empty.error && (
        <p role="alert" className="text-danger text-sm">
          <Trans>Some notes could not be deleted. Try again.</Trans>
        </p>
      )}
      {error ? (
        <p role="alert" className="text-danger text-sm">
          <Trans>Could not load the list</Trans>
        </p>
      ) : !isLoading && sessions.length === 0 ? (
        <EmptyState icon={Trash} title={<Trans>The Trash is empty.</Trans>} />
      ) : (
        <ul className="divide-border-muted border-border flex flex-col divide-y rounded-lg border">
          {sessions.map((session) => (
            <TrashRow key={session.id} session={session} />
          ))}
        </ul>
      )}
      <DestructiveConfirmationDialog
        open={confirmEmpty}
        onOpenChange={setConfirmEmpty}
        title={t`Empty Trash?`}
        description={t`Every note in the Trash and its recording will be deleted. This can't be undone.`}
        confirmLabel={t`Empty Trash`}
        onConfirm={() => {
          setConfirmEmpty(false);
          empty.mutate();
        }}
      />
    </Page>
  );
}

function TrashRow({ session }: { session: TrashedSession }) {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const [confirmDelete, setConfirmDelete] = useState(false);
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: TRASH_QUERY_KEY });
  const restore = useMutation({
    mutationFn: () => restoreTrashedSession(session.id),
    onSettled: refresh,
  });
  const remove = useMutation({
    mutationFn: () => deleteTrashedSessionForever(session.id),
    onSettled: refresh,
  });
  const title = session.title.trim() || t`Untitled`;
  const deletedAt = new Date(session.deleted_at);
  const deletedOn = Number.isNaN(deletedAt.getTime())
    ? null
    : i18n.date(deletedAt, {
        month: "short",
        day: "numeric",
        hour: "numeric",
        minute: "2-digit",
      });
  const daysLeft = trashDaysLeft(session.deleted_at);
  const busy = restore.isPending || remove.isPending;

  return (
    <li className="flex items-center justify-between gap-4 px-3.5 py-3">
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium">{title}</p>
        <p className="text-muted-foreground text-xs">
          {deletedOn && (
            <>
              <Trans>Deleted {deletedOn}</Trans>
              {" · "}
            </>
          )}
          <Plural value={daysLeft} one="# day left" other="# days left" />
        </p>
        {(restore.error || remove.error) && (
          <p role="alert" className="text-danger text-xs">
            <Trans>That didn't work. Try again.</Trans>
          </p>
        )}
      </div>
      <div className="flex shrink-0 gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() => restore.mutate()}
        >
          <Trans>Restore</Trans>
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="text-danger"
          disabled={busy}
          onClick={() => setConfirmDelete(true)}
        >
          <Trans>Delete forever</Trans>
        </Button>
      </div>
      <DestructiveConfirmationDialog
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        title={t`Delete "${title}" forever?`}
        description={t`The note and its recording will be deleted. This can't be undone.`}
        confirmLabel={t`Delete forever`}
        onConfirm={() => {
          setConfirmDelete(false);
          remove.mutate();
        }}
      />
    </li>
  );
}
