import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import {
  commands,
  type Connection,
  type CreatedInvitation,
  type Invitation,
  type Member,
  type Space,
  type SpaceRole,
  type UpdateSpace,
} from "@anlg/plugin-server";
import { House, LockKey, Plus, UsersThree } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import {
  CONNECTIONS_KEY,
  formatDate,
  serverKey,
  serverRequest,
  unwrap,
  useConnections,
  useServerGet,
  useServerMutation,
} from "./api";
import { RecoveryKeyDialog } from "./recovery-key";
import {
  CopyField,
  DataTable,
  Segmented,
  ServerSection,
  StatusBadge,
  Ticks,
} from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";

export type SpaceEntry = { connection: Connection; space: Space };

/** Every space on every connected server. */
export function useAllSpaces() {
  const { data: connections = [] } = useConnections();
  const results = useQueries({
    queries: connections.map((connection) => ({
      queryKey: serverKey(connection.id, "/v1/spaces"),
      queryFn: () => serverRequest<Space[]>(connection.id, "GET", "/v1/spaces"),
    })),
  });
  const spaces: SpaceEntry[] = connections.flatMap((connection, index) =>
    (results[index]?.data ?? []).map((space) => ({ connection, space })),
  );
  return { connections, spaces, isLoading: results.some((r) => r.isLoading) };
}

export function useRoleLabel() {
  const { t } = useLingui();
  return (role: SpaceRole) =>
    ({
      owner: t`Owner`,
      admin: t`Admin`,
      editor: t`Editor`,
      commenter: t`Commenter`,
      viewer: t`Viewer`,
    })[role];
}

const ASSIGNABLE: SpaceRole[] = ["admin", "editor", "commenter", "viewer"];

export function SettingsSpaces() {
  const { t } = useLingui();
  const { connections, spaces } = useAllSpaces();
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [joining, setJoining] = useState(false);
  const current =
    spaces.find((entry) => entry.space.id === selected) ?? spaces[0] ?? null;

  if (connections.length === 0) {
    return (
      <div className="flex flex-col gap-4">
        <SettingsPageTitle title={<Trans>Spaces</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Spaces live on a server. Add one in Settings → Servers to share
            notes with family or a team.
          </Trans>
        </p>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-6">
      <SettingsPageTitle title={<Trans>Spaces</Trans>} />
      <div className="flex flex-col gap-6 md:flex-row">
        <nav className="flex shrink-0 flex-col gap-1 md:w-52">
          <span className="text-muted-foreground px-2 text-xs">
            <Trans>Your spaces</Trans>
          </span>
          {spaces.map(({ connection, space }) => {
            const Icon = space.memberCount > 1 ? UsersThree : House;
            const synced = connection.spaceId === space.id;
            return (
              <button
                key={space.id}
                type="button"
                onClick={() => setSelected(space.id)}
                className={cn([
                  "flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm",
                  current?.space.id === space.id
                    ? "bg-pressed"
                    : "hover:bg-hover",
                ])}
              >
                <Icon className="size-4 shrink-0" />
                <span className="min-w-0 flex-1 truncate">{space.name}</span>
                {synced && (
                  <span
                    className="size-1.5 rounded-full bg-emerald-500"
                    title={t`This computer syncs with this space`}
                  />
                )}
                {space.encrypted && (
                  <LockKey className="text-muted-foreground size-3.5" />
                )}
              </button>
            );
          })}
          <Button
            variant="ghost"
            size="sm"
            className="justify-start"
            onClick={() => setCreating(true)}
          >
            <Plus className="size-3.5" />
            <Trans>New space</Trans>
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="justify-start"
            onClick={() => setJoining(true)}
          >
            <Trans>Join with an invitation</Trans>
          </Button>
        </nav>
        <div className="min-w-0 flex-1">
          {current && (
            <SpaceDetail
              key={current.space.id}
              connection={current.connection}
              space={current.space}
            />
          )}
        </div>
      </div>
      <NewSpaceDialog
        open={creating}
        connections={connections}
        onClose={() => setCreating(false)}
      />
      <AcceptInviteDialog open={joining} onClose={() => setJoining(false)} />
    </div>
  );
}

function SpaceDetail({
  connection,
  space,
}: {
  connection: Connection;
  space: Space;
}) {
  const { t } = useLingui();
  const roleLabel = useRoleLabel();
  const queryClient = useQueryClient();
  const [inviting, setInviting] = useState(false);
  const [newKey, setNewKey] = useState<string | null>(null);
  const manage = space.role === "owner" || space.role === "admin";
  const base = `/v1/spaces/${space.id}`;
  const members = useServerGet<Member[]>(connection.id, `${base}/members`);
  const invitations = useServerGet<Invitation[]>(
    connection.id,
    manage ? `${base}/invitations` : null,
  );
  const setRole = useServerMutation<{ userId: string; role: SpaceRole }>(
    connection.id,
    ({ userId, role }) => ({
      method: "PATCH",
      path: `${base}/members/${userId}`,
      body: { role },
    }),
  );
  const update = useServerMutation<Partial<UpdateSpace>>(
    connection.id,
    (body) => ({ method: "PATCH", path: base, body }),
  );
  const removeMember = useServerMutation<string>(connection.id, (userId) => ({
    method: "DELETE",
    path: `${base}/members/${userId}`,
  }));
  const revoke = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `${base}/invitations/${id}`,
  }));
  const bind = useMutation({
    mutationFn: async (spaceId: string | null) => {
      const bound = await unwrap(
        await commands.bindSpace(connection.id, spaceId, null),
      );
      if (bound.newRecoveryKey) setNewKey(bound.newRecoveryKey);
      // A failed first sync shows on the server's page; the binding stands.
      if (bound.connection.spaceId) await commands.syncNow(connection.id);
    },
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY }),
    onError: (error) => toast.error(error.message),
  });
  const synced = connection.spaceId === space.id;
  const pending = (invitations.data ?? []).filter(
    (invitation) => !invitation.acceptedAt && !invitation.revokedAt,
  );

  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-start justify-between gap-3">
        <div className="flex flex-col gap-0.5">
          <h2 className="text-lg font-semibold">{space.name}</h2>
          <span className="text-muted-foreground text-xs">
            {connection.name} ·{" "}
            {space.encrypted ? t`encrypted` : t`not encrypted`} ·{" "}
            {space.memberCount === 1
              ? t`1 person`
              : t`${space.memberCount} people`}
          </span>
        </div>
        {manage && (
          <Button onClick={() => setInviting(true)}>
            <Plus className="size-3.5" />
            <Trans>Invite</Trans>
          </Button>
        )}
      </div>

      <DataTable
        head={[t`Person`, t`Role`, ""]}
        rows={[
          ...(members.data ?? []).map((member) => ({
            key: member.userId,
            cells: [
              <div className="flex flex-col">
                <span className="font-medium">
                  {member.name}
                  {member.userId === connection.user.id && (
                    <span className="text-muted-foreground font-normal">
                      {" "}
                      · <Trans>you</Trans>
                    </span>
                  )}
                </span>
                {member.email && (
                  <span className="text-muted-foreground text-xs">
                    {member.email}
                  </span>
                )}
              </div>,
              manage && member.role !== "owner" ? (
                <Select
                  value={member.role}
                  onValueChange={(role) =>
                    setRole.mutate({
                      userId: member.userId,
                      role: role as SpaceRole,
                    })
                  }
                >
                  <SelectTrigger className="h-7 w-32">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {ASSIGNABLE.map((role) => (
                      <SelectItem key={role} value={role}>
                        {roleLabel(role)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              ) : (
                roleLabel(member.role)
              ),
              manage &&
                member.role !== "owner" &&
                member.userId !== connection.user.id && (
                  <Button
                    variant="ghost"
                    size="sm"
                    className="text-danger"
                    onClick={() => removeMember.mutate(member.userId)}
                  >
                    <Trans>Remove</Trans>
                  </Button>
                ),
            ],
          })),
          ...pending.map((invitation) => ({
            key: invitation.id,
            cells: [
              <div className="flex flex-col">
                <span className="font-medium">
                  {invitation.email ?? t`Invitation link`}
                </span>
                <span className="text-muted-foreground text-xs">
                  <Trans>
                    Invitation sent · expires {formatDate(invitation.expiresAt)}
                  </Trans>
                </span>
              </div>,
              <StatusBadge tone="neutral">
                <Trans>Pending</Trans>
              </StatusBadge>,
              <Button
                variant="ghost"
                size="sm"
                className="text-danger"
                onClick={() => revoke.mutate(invitation.id)}
              >
                <Trans>Revoke</Trans>
              </Button>,
            ],
          })),
        ]}
      />

      <ServerSection title={<Trans>Space</Trans>}>
        <SettingRow
          title={<Trans>Sync this computer with this space</Trans>}
          description={
            synced ? (
              <Trans>
                Your local notes sync with this space. Notes you share in it
                follow each note's permissions.
              </Trans>
            ) : (
              <Trans>
                Your local library syncs with one space at a time. Choosing this
                one sends all your notes here and stops the sync with any other.
              </Trans>
            )
          }
          controlWidth="content"
        >
          {() =>
            synced ? (
              <Button
                variant="outline"
                disabled={bind.isPending}
                onClick={() => bind.mutate(null)}
              >
                <Trans>Stop syncing</Trans>
              </Button>
            ) : (
              <Button
                variant="outline"
                disabled={bind.isPending}
                onClick={() => bind.mutate(space.id)}
              >
                <Trans>Sync here</Trans>
              </Button>
            )
          }
        </SettingRow>
        {manage && !space.encrypted && (
          <>
            <SettingSwitchRow
              title={<Trans>Send meeting recordings</Trans>}
              description={
                <Trans>
                  Computers that sync here send the audio of the last 30 days'
                  meetings and of new ones. Only the person who recorded opens
                  it. Agents never do.
                </Trans>
              }
              checked={space.uploadRecordings ?? false}
              onChange={(uploadRecordings) =>
                update.mutate({ uploadRecordings })
              }
            />
            <SettingSwitchRow
              title={<Trans>Send meeting attachments</Trans>}
              description={
                <Trans>
                  Images, videos and documents added to meetings. Members of
                  this space can open them.
                </Trans>
              }
              checked={space.uploadAttachments ?? false}
              onChange={(uploadAttachments) =>
                update.mutate({ uploadAttachments })
              }
            />
          </>
        )}
        {space.role !== "owner" && (
          <SettingRow
            title={<Trans>Leave space</Trans>}
            description={<Trans>You lose access to this space's notes.</Trans>}
            controlWidth="content"
          >
            {() => (
              <Button
                variant="ghost"
                className="text-danger"
                onClick={async () => {
                  if (await ask(t`Leave ${space.name}?`, { kind: "warning" }))
                    removeMember.mutate(connection.user.id);
                }}
              >
                <Trans>Leave</Trans>
              </Button>
            )}
          </SettingRow>
        )}
      </ServerSection>

      <InviteDialog
        open={inviting}
        connection={connection}
        space={space}
        onClose={() => setInviting(false)}
      />
      <RecoveryKeyDialog
        recoveryKey={newKey}
        firstTime
        onClose={() => setNewKey(null)}
      />
    </div>
  );
}

function NewSpaceDialog({
  open,
  connections,
  onClose,
}: {
  open: boolean;
  connections: Connection[];
  onClose: () => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const create = useMutation({
    mutationFn: (value: {
      connectionId: string;
      name: string;
      encrypted: boolean;
    }) =>
      serverRequest<Space>(value.connectionId, "POST", "/v1/spaces", {
        name: value.name.trim(),
        encrypted: value.encrypted,
        keyId: null,
      }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
      onClose();
    },
    onError: (error) => toast.error(error.message),
  });
  const form = useForm({
    defaultValues: {
      connectionId: connections[0]?.id ?? "",
      name: "",
      encrypted: false,
    },
    onSubmit: ({ value }) => {
      if (value.name.trim()) create.mutate(value);
    },
  });

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-sm">
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              <Trans>New space</Trans>
            </DialogTitle>
          </DialogHeader>
          <form.Field name="name">
            {(field) => (
              <Input
                autoFocus
                placeholder={t`Family, Product team…`}
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            )}
          </form.Field>
          {connections.length > 1 && (
            <form.Field name="connectionId">
              {(field) => (
                <Select
                  value={field.state.value}
                  onValueChange={field.handleChange}
                >
                  <SelectTrigger className="h-7">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {connections.map((connection) => (
                      <SelectItem key={connection.id} value={connection.id}>
                        {connection.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </form.Field>
          )}
          <form.Field name="encrypted">
            {(field) => (
              <label className="flex items-start gap-2 text-sm">
                <Checkbox
                  className="mt-0.5"
                  checked={field.state.value}
                  onCheckedChange={(value) =>
                    field.handleChange(value === true)
                  }
                />
                <span className="flex flex-col">
                  <Trans>End-to-end encrypted</Trans>
                  <span className="text-muted-foreground text-xs">
                    <Trans>
                      Not even the server reads it, so agents and search on the
                      server do not work in this space. Processing on the server
                      needs your permission.
                    </Trans>
                  </span>
                </span>
              </label>
            )}
          </form.Field>
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={onClose}>
              <Trans>Cancel</Trans>
            </Button>
            <Button type="submit" disabled={create.isPending}>
              <Trans>Create</Trans>
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function InviteDialog({
  open,
  connection,
  space,
  onClose,
}: {
  open: boolean;
  connection: Connection;
  space: Space;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const roleLabel = useRoleLabel();
  const queryClient = useQueryClient();
  const [mode, setMode] = useState<"email" | "link">("email");
  const send = useMutation({
    mutationFn: async (value: { emails: string; role: SpaceRole }) => {
      const path = `/v1/spaces/${space.id}/invitations`;
      if (mode === "link") {
        return [
          await serverRequest<CreatedInvitation>(connection.id, "POST", path, {
            email: null,
            role: value.role,
          }),
        ];
      }
      const emails = value.emails
        .split(/[\s,;]+/)
        .map((email) => email.trim())
        .filter(Boolean);
      return Promise.all(
        emails.map((email) =>
          serverRequest<CreatedInvitation>(connection.id, "POST", path, {
            email,
            role: value.role,
          }),
        ),
      );
    },
    onSuccess: (created) => {
      void queryClient.invalidateQueries({
        queryKey: ["servers", connection.id],
      });
      if (mode === "email" && created.every((invite) => invite.emailed)) {
        toast.success(t`Invitations sent`);
        close();
      }
    },
    onError: (error) => toast.error(error.message),
  });
  const form = useForm({
    defaultValues: { emails: "", role: "editor" as SpaceRole },
    onSubmit: ({ value }) => send.mutate(value),
  });
  const close = () => {
    send.reset();
    form.reset();
    onClose();
  };
  const links = (send.data ?? []).filter(
    (invite) => mode === "link" || !invite.emailed,
  );

  return (
    <Dialog open={open} onOpenChange={(next) => !next && close()}>
      <DialogContent className="max-w-md">
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              <Trans>Invite to {space.name}</Trans>
            </DialogTitle>
          </DialogHeader>
          <Segmented
            value={mode}
            onChange={setMode}
            options={[
              { value: "email", label: t`By email` },
              { value: "link", label: t`By link` },
            ]}
          />
          {mode === "email" && (
            <form.Field name="emails">
              {(field) => (
                <Input
                  autoFocus
                  placeholder="bia@company.com, caio@company.com"
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                />
              )}
            </form.Field>
          )}
          <form.Field name="role">
            {(field) => (
              <Select
                value={field.state.value}
                onValueChange={(role) => field.handleChange(role as SpaceRole)}
              >
                <SelectTrigger className="h-7">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {ASSIGNABLE.map((role) => (
                    <SelectItem key={role} value={role}>
                      {roleLabel(role)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </form.Field>
          <p className="text-muted-foreground text-xs">
            {space.encrypted ? (
              <Trans>
                The invitation lasts 30 days. This space is encrypted, and this
                version cannot hand its key to other people yet: they will join
                but cannot read its notes. Use a space without encryption to
                work with others for now.
              </Trans>
            ) : (
              <Trans>The invitation lasts 30 days and can be revoked.</Trans>
            )}
          </p>
          {links.length > 0 && (
            <div className="flex flex-col gap-2">
              <p className="text-xs">
                {mode === "link" ? (
                  <Trans>Send this link to the person:</Trans>
                ) : (
                  <Trans>
                    This server cannot send email. Send these links yourself:
                  </Trans>
                )}
              </p>
              {links.map((invite) => (
                <CopyField key={invite.invitation.id} value={invite.link} />
              ))}
            </div>
          )}
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={close}>
              {links.length > 0 ? <Trans>Done</Trans> : <Trans>Cancel</Trans>}
            </Button>
            {links.length === 0 && (
              <Button type="submit" disabled={send.isPending}>
                {mode === "link" ? (
                  <Trans>Create link</Trans>
                ) : (
                  <Trans>Send invitations</Trans>
                )}
              </Button>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** Reads `librelog://invite?server=…&token=…`. */
export function parseInviteLink(
  link: string,
): { server: string; token: string } | null {
  try {
    const url = new URL(link.trim());
    const server = url.searchParams.get("server");
    const token = url.searchParams.get("token");
    return server && token ? { server, token } : null;
  } catch {
    return null;
  }
}

const sameServer = (a: string, b: string) =>
  a.replace(/\/+$/, "").toLowerCase() === b.replace(/\/+$/, "").toLowerCase();

export function AcceptInviteDialog({
  open,
  initialLink,
  onClose,
}: {
  open: boolean;
  initialLink?: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const roleLabel = useRoleLabel();
  const queryClient = useQueryClient();
  const { data: connections = [] } = useConnections();
  const [link, setLink] = useState(initialLink ?? "");
  const invite = parseInviteLink(link);
  const connection = invite
    ? connections.find((c) => sameServer(c.url, invite.server))
    : undefined;
  const preview = useQueries({
    queries: [
      {
        queryKey: ["servers", connection?.id, "invite", invite?.token],
        queryFn: () =>
          serverRequest<{
            spaceName: string;
            inviterName: string | null;
            role: SpaceRole;
            encrypted: boolean;
            memberCount: number;
          }>(connection!.id, "POST", "/v1/invitations/preview", {
            token: invite!.token,
          }),
        enabled: !!connection && !!invite,
        retry: false,
      },
    ],
  })[0];
  const accept = useMutation({
    mutationFn: () =>
      serverRequest<Space>(connection!.id, "POST", "/v1/invitations/accept", {
        token: invite!.token,
      }),
    onSuccess: (space) => {
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
      toast.success(t`You joined ${space.name}`);
      setLink("");
      onClose();
    },
    onError: (error) => toast.error(error.message),
  });
  const info = preview?.data;

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            {info?.inviterName ? (
              <Trans>{info.inviterName} invited you</Trans>
            ) : (
              <Trans>Join with an invitation</Trans>
            )}
          </DialogTitle>
          {!initialLink && (
            <DialogDescription>
              <Trans>Paste the invitation link you received.</Trans>
            </DialogDescription>
          )}
        </DialogHeader>
        {!initialLink && (
          <Input
            autoFocus
            placeholder="librelog://invite?…"
            value={link}
            onChange={(event) => setLink(event.target.value)}
          />
        )}
        {invite && !connection && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              This invitation is for {invite.server}. Add that server in
              Settings → Servers first, then open the link again.
            </Trans>
          </p>
        )}
        {preview?.error && (
          <p className="text-danger text-xs">{preview.error.message}</p>
        )}
        {info && connection && (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-3">
              <UsersThree className="size-6" />
              <div className="flex flex-col">
                <span className="text-sm font-medium">{info.spaceName}</span>
                <span className="text-muted-foreground text-xs">
                  {connection.name} ·{" "}
                  {info.memberCount === 1
                    ? t`1 person`
                    : t`${info.memberCount} people`}
                  {info.encrypted && ` · ${t`encrypted`}`}
                </span>
              </div>
            </div>
            <Ticks
              items={[
                t`You join as ${roleLabel(info.role)}.`,
                info.encrypted
                  ? t`The server cannot read this space's notes.`
                  : t`The server can read this space's notes to search and process them.`,
              ]}
            />
          </div>
        )}
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            <Trans>Decline</Trans>
          </Button>
          <Button
            disabled={!info || accept.isPending}
            onClick={() => accept.mutate()}
          >
            <Trans>Accept invitation</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
