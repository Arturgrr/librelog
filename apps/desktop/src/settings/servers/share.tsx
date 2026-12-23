import { Trans, useLingui } from "@lingui/react/macro";

import type {
  Connection,
  Member,
  Permission,
  ResourceKind,
  ResourceShare,
  Space,
} from "@anlg/plugin-server";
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

import { useServerGet, useServerMutation } from "./api";
import { useAllSpaces, useRoleLabel } from "./spaces";
import { DataTable } from "./ui";

import { useNoteSpace } from "~/spaces/queries";

/** The team space a note is in, once the team has the note. */
export function useShareTarget(sessionId: string): {
  connection: Connection;
  space: Space;
} | null {
  const { spaces } = useAllSpaces();
  const home = useNoteSpace(sessionId);
  if (!home?.team || home.held) return null;
  return spaces.find(({ space }) => space.id === home.spaceId) ?? null;
}

const INHERIT = "inherit";

export function ShareDialog({
  open,
  kind,
  resourceId,
  title,
  onOpenChange,
}: {
  open: boolean;
  kind: ResourceKind;
  resourceId: string;
  title: string;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useLingui();
  const roleLabel = useRoleLabel();
  const target = useShareTarget(resourceId);
  const connectionId = target?.connection.id;
  const base = target ? `/v1/spaces/${target.space.id}` : null;
  const members = useServerGet<Member[]>(
    connectionId,
    open && base ? `${base}/members` : null,
  );
  const shares = useServerGet<ResourceShare[]>(
    connectionId,
    open && base ? `${base}/shares` : null,
  );
  const share = useServerMutation<{ userId: string; permission: Permission }>(
    connectionId,
    ({ userId, permission }) => ({
      method: "POST",
      path: `${base}/shares`,
      body: { kind, resourceId, userId, permission },
    }),
  );
  const unshare = useServerMutation<string>(connectionId, (id) => ({
    method: "DELETE",
    path: `${base}/shares/${id}`,
  }));
  const manage =
    target?.space.role === "owner" || target?.space.role === "admin";
  const own = (shares.data ?? []).filter(
    (item) => item.kind === kind && item.resourceId === resourceId,
  );
  const permissionLabel = (permission: Permission) =>
    ({ view: t`Can view`, comment: t`Can comment`, edit: t`Can edit` })[
      permission
    ];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>Share “{title}”</Trans>
          </DialogTitle>
          <DialogDescription>
            {target ? (
              <Trans>
                Everyone in {target.space.name} gets their space role here. You
                can make it view or comment only for a person below.
              </Trans>
            ) : (
              <Trans>
                Sync this computer with a shared space in Settings → Spaces to
                share notes and folders.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>
        {target && (
          <DataTable
            head={[t`Person`, t`Access`]}
            rows={(members.data ?? [])
              .filter((member) => member.userId !== target.connection.user.id)
              .map((member) => {
                const exception = own.find((s) => s.userId === member.userId);
                return {
                  key: member.userId,
                  cells: [
                    <span className="font-medium">{member.name}</span>,
                    <Select
                      disabled={
                        !manage ||
                        member.role === "owner" ||
                        member.role === "viewer"
                      }
                      value={exception?.permission ?? INHERIT}
                      onValueChange={(value) => {
                        if (value === INHERIT) {
                          if (exception) unshare.mutate(exception.id);
                        } else {
                          share.mutate({
                            userId: member.userId,
                            permission: value as Permission,
                          });
                        }
                      }}
                    >
                      <SelectTrigger className="h-7 w-44">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value={INHERIT}>
                          {t`As in the space (${roleLabel(member.role)})`}
                        </SelectItem>
                        {(["view", "comment"] as const).map((p) => (
                          <SelectItem key={p} value={p}>
                            {permissionLabel(p)}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>,
                  ],
                };
              })}
          />
        )}
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>
            <Trans>Done</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
