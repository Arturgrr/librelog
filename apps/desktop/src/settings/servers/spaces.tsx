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
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { leaveTeam } from "~/spaces/moving";
import { type Team, useTeams } from "~/spaces/queries";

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
  const teams = useTeams();
  const current =
    spaces.find((entry) => entry.space.id === selected) ?? spaces[0] ?? null;
  // Personal ones first: every note is one of them unless it is a company's.
  const sorted = [...spaces].sort(
    (a, b) => Number(!!a.space.team) - Number(!!b.space.team),
  );

  if (connections.length === 0) {
    return (
      <div className="flex flex-col gap-4">
        <SettingsPageTitle title={<Trans>Spaces</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Your notes are personal and stay on this computer. Add a server in
            Settings → Servers to sync them, or to work with a company's notes
            in a space of their own.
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
          {sorted.map(({ connection, space }) => {
            const Icon = space.team ? UsersThree : House;
            const synced = space.team
              ? teams.some((team) => team.spaceId === space.id)
              : connection.spaceId === space.id;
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
        key={creating ? "open" : "closed"}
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
  const joined = useTeams().find((team) => team.spaceId === space.id) ?? null;
  const pending = (invitations.data ?? []).filter(
    (invitation) => !invitation.acceptedAt && !invitation.revokedAt,
  );

  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-start justify-between gap-3">
        <div className="flex flex-col gap-0.5">
          <h2 className="text-lg font-semibold">{space.name}</h2>
          <span className="text-muted-foreground text-xs">
            {connection.name} · {space.team ? t`team space` : t`personal`}
            {space.encrypted && ` · ${t`encrypted`}`} ·{" "}
            {space.memberCount === 1
              ? t`1 person`
              : t`${space.memberCount} people`}
          </span>
        </div>
        {manage && space.team && (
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
        {space.team ? (
          <TeamOnThisComputer
            connection={connection}
            space={space}
            team={joined}
          />
        ) : connection.personal === false ? (
          <p className="text-muted-foreground text-sm">
            <Trans>
              This server is marked as a company's, so your personal notes do
              not sync with it. Change it in Settings → Servers.
            </Trans>
          </p>
        ) : (
          <SettingRow
            title={<Trans>Sync your personal notes here</Trans>}
            description={
              synced ? (
                <Trans>
                  Your personal notes sync with this space. Notes of a company
                  never come here.
                </Trans>
              ) : (
                <Trans>
                  Personal notes sync with one space at a time. Choosing this
                  one stops the sync with any other. Notes of a company stay in
                  the company's space.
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
        )}
        {manage && !space.encrypted && (
          <>
            <SettingSwitchRow
              title={<Trans>Send meeting recordings</Trans>}
              description={
                <Trans>
                  Computers that sync here send the audio of the last 30 days'
                  meetings and of new ones. In a team space its members can
                  listen to it. Agents never do.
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
                  if (
                    !(await ask(
                      t`Leave ${space.name}? Its notes are removed from this computer. Notes not sent yet stay.`,
                      { kind: "warning" },
                    ))
                  )
                    return;
                  if (joined) await leaveTeam(space.id, true);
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

/** A team's notes on this computer: kept or not, in which folder, with whose models. */
function TeamOnThisComputer({
  connection,
  space,
  team,
}: {
  connection: Connection;
  space: Space;
  team: Team | null;
}) {
  const { t } = useLingui();
  const [leaving, setLeaving] = useState(false);
  const onError = (error: Error) => {
    toast.error(error.message);
  };
  const join = useMutation({
    mutationFn: () => joinTeam(connection.id, space.id),
    onSuccess: (folder) =>
      toast.success(t`${space.name} is on this computer`, {
        description: t`Its notes are in the folder ${folder}.`,
      }),
    onError,
  });
  const leave = useMutation({
    mutationFn: (removeNotes: boolean) => leaveTeam(space.id, removeNotes),
    onSuccess: () => setLeaving(false),
    onError,
  });
  const models = useMutation({
    mutationFn: async (value: string) =>
      unwrap(commands.useTeamModels(space.id, value === "team")),
    onError,
  });

  if (space.encrypted) {
    return (
      <p className="text-muted-foreground text-sm">
        <Trans>
          End-to-end encrypted team spaces are not supported yet, so its notes
          cannot come to this computer.
        </Trans>
      </p>
    );
  }
  if (!team) {
    return (
      <SettingRow
        title={<Trans>Use on this computer</Trans>}
        description={
          <Trans>
            Its notes get a folder of their own here. Your personal notes stay
            yours: none is sent unless you move it.
          </Trans>
        }
        controlWidth="content"
      >
        {() => (
          <Button disabled={join.isPending} onClick={() => join.mutate()}>
            <Trans>Add to this computer</Trans>
          </Button>
        )}
      </SettingRow>
    );
  }
  return (
    <>
      {team.lastError && (
        <p className="text-danger text-xs">{team.lastError}</p>
      )}
      <SettingRow
        title={<Trans>On this computer</Trans>}
        description={
          <Trans>
            Its notes are in the folder {team.rootFolder}. What you create there
            is the company's; your other notes are never sent.
          </Trans>
        }
        controlWidth="content"
      >
        {() => (
          <Button variant="outline" onClick={() => setLeaving(true)}>
            <Trans>Remove from this computer</Trans>
          </Button>
        )}
      </SettingRow>
      <SettingRow
        title={<Trans>Models for its notes</Trans>}
        description={
          team.models === "team" ? (
            <Trans>
              Transcribed and summarized on {connection.name}, so the text shows
              up after the meeting. What that server has no model for uses
              yours.
            </Trans>
          ) : (
            <Trans>
              Transcribed and summarized with the models you chose in Settings,
              with live text if yours has it.
            </Trans>
          )
        }
      >
        {(label) => (
          <Select
            value={models.isPending ? models.variables : team.models}
            onValueChange={(value) => models.mutate(value)}
          >
            <SelectTrigger className={SETTING_CONTROL_CLASS} {...label}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="team">{t`The company's`}</SelectItem>
              <SelectItem value="own">{t`Mine`}</SelectItem>
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <Dialog open={leaving} onOpenChange={setLeaving}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>
              <Trans>Remove {space.name} from this computer?</Trans>
            </DialogTitle>
            <DialogDescription>
              <Trans>
                The company keeps everything that was sent. Notes that were not
                sent yet stay here either way.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setLeaving(false)}>
              <Trans>Cancel</Trans>
            </Button>
            <Button
              variant="outline"
              disabled={leave.isPending}
              onClick={() => leave.mutate(false)}
            >
              <Trans>Keep the notes here</Trans>
            </Button>
            <Button
              disabled={leave.isPending}
              onClick={() => leave.mutate(true)}
            >
              <Trans>Remove the notes</Trans>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** Brings a team's notes to this computer and returns their folder. */
async function joinTeam(connectionId: string, spaceId: string) {
  const folder = await unwrap(commands.joinTeam(connectionId, spaceId));
  // A failed first sync shows on the space's page; the team stays joined.
  await commands.syncNow(connectionId);
  return folder;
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
      team: boolean;
      encrypted: boolean;
    }) =>
      serverRequest<Space>(value.connectionId, "POST", "/v1/spaces", {
        name: value.name.trim(),
        team: value.team,
        encrypted: !value.team && value.encrypted,
        keyId: null,
      }).then(async (space) => {
        // Whoever makes a team's space works in it.
        if (value.team) await joinTeam(value.connectionId, space.id);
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
      team: true,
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
          <form.Field name="team">
            {(field) => (
              <div className="flex flex-col gap-2">
                <Segmented
                  value={field.state.value ? "team" : "personal"}
                  onChange={(value) => field.handleChange(value === "team")}
                  options={[
                    { value: "team", label: t`Team space` },
                    { value: "personal", label: t`Personal` },
                  ]}
                />
                <p className="text-muted-foreground text-xs">
                  {field.state.value ? (
                    <Trans>
                      For a company or group. The people you invite see its
                      notes, and only the notes made or moved there go to it.
                    </Trans>
                  ) : (
                    <Trans>
                      Only for you, to sync your personal notes between your
                      computers.
                    </Trans>
                  )}
                </p>
              </div>
            )}
          </form.Field>
          <form.Field name="name">
            {(field) => (
              <Input
                autoFocus
                placeholder={t`Acme, Product team…`}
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
          <form.Subscribe selector={(state) => state.values.team}>
            {(team) =>
              team ? null : (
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
                            Not even the server reads it, so agents and search
                            on the server do not work in this space. Processing
                            on the server needs your permission.
                          </Trans>
                        </span>
                      </span>
                    </label>
                  )}
                </form.Field>
              )
            }
          </form.Subscribe>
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
    mutationFn: async () => {
      const space = await serverRequest<Space>(
        connection!.id,
        "POST",
        "/v1/invitations/accept",
        { token: invite!.token },
      );
      if (!space.encrypted) await joinTeam(connection!.id, space.id);
      return space;
    },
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
                t`Its notes get a folder of their own on this computer. Your personal notes are not sent.`,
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
