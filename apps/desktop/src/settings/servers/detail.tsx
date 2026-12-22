import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import {
  commands,
  type Connection,
  type Device,
  type Job,
  type Model,
  type PairingCode,
  type ServerSettings,
  type ServerStatus,
  type User,
} from "@anlg/plugin-server";
import {
  ArrowsClockwise,
  CaretRight,
  Code,
  DownloadSimple,
  Trash,
  X,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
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
  formatBytes,
  hostOf,
  isServerAdmin,
  timeAgo,
  unwrap,
  useServerGet,
  useServerMutation,
} from "./api";
import { Backups } from "./backups";
import { MoveServer } from "./move";
import { Processing } from "./processing";
import {
  CopyField,
  DataTable,
  Meter,
  Segmented,
  ServerSection,
  StatusBadge,
} from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useTeams } from "~/spaces/queries";

type Tab =
  | "overview"
  | "processing"
  | "models"
  | "users"
  | "devices"
  | "backups"
  | "updates";

export function ServerDetail({
  connection,
  onBack,
}: {
  connection: Connection;
  onBack: () => void;
}) {
  const { t } = useLingui();
  const [tab, setTab] = useState<Tab>("overview");
  const status = useServerGet<ServerStatus>(connection.id, "/v1/status", {
    refetchInterval: 10_000,
  });
  const admin = isServerAdmin(connection);
  const tabs: { id: Tab; label: string }[] = [
    { id: "overview", label: t`Overview` },
    ...(admin
      ? [
          {
            id: "processing" as const,
            label: t({ message: "Processing", context: "server settings tab" }),
          },
        ]
      : []),
    { id: "models", label: t`Models` },
    {
      id: "users",
      label: connection.kind === "cloud" ? t`Usage` : t`Users and quotas`,
    },
    { id: "devices", label: t`Devices` },
    ...(admin ? [{ id: "backups" as const, label: t`Backups` }] : []),
    { id: "updates", label: t`Server` },
  ];

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-2">
        <button
          type="button"
          onClick={onBack}
          className="text-muted-foreground hover:text-foreground flex items-center gap-1 self-start text-xs"
        >
          <Trans>Servers</Trans>
          <CaretRight className="size-3" />
          <span>{connection.name}</span>
        </button>
        <SettingsPageTitle title={connection.name} />
        <div className="flex flex-wrap items-center gap-2">
          {status.isError ? (
            <StatusBadge tone="danger">
              <Trans>Unreachable</Trans>
            </StatusBadge>
          ) : (
            <StatusBadge tone="ok">
              <Trans>Connected</Trans>
            </StatusBadge>
          )}
          <span className="text-muted-foreground text-xs">
            {hostOf(connection)}
            {status.data && ` · librelog-server ${status.data.info.version}`}
          </span>
        </div>
      </div>

      <div
        role="tablist"
        className="border-border flex gap-4 overflow-x-auto border-b"
      >
        {tabs.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={tab === item.id}
            onClick={() => setTab(item.id)}
            className={cn([
              "-mb-px border-b-2 pb-2 text-sm whitespace-nowrap",
              tab === item.id
                ? "border-foreground text-foreground"
                : "text-muted-foreground border-transparent",
            ])}
          >
            {item.label}
          </button>
        ))}
      </div>

      {tab === "overview" && (
        <Overview connection={connection} status={status.data} />
      )}
      {tab === "processing" && <Processing connection={connection} />}
      {tab === "models" && <Models connection={connection} />}
      {tab === "users" && (
        <Users connection={connection} status={status.data} />
      )}
      {tab === "devices" && <Devices connection={connection} />}
      {tab === "backups" && <Backups connection={connection} />}
      {tab === "updates" && (
        <Updates
          connection={connection}
          status={status.data}
          onRemoved={onBack}
        />
      )}
    </div>
  );
}

function Stat({
  label,
  value,
  detail,
}: {
  label: string;
  value: React.ReactNode;
  detail?: React.ReactNode;
}) {
  return (
    <div className="border-border flex flex-col gap-1.5 rounded-md border p-3">
      <span className="text-muted-foreground text-xs">{label}</span>
      <span className="text-sm font-medium">{value}</span>
      {detail}
    </div>
  );
}

function Overview({
  connection,
  status,
}: {
  connection: Connection;
  status: ServerStatus | undefined;
}) {
  const { t } = useLingui();
  const jobs = useServerGet<Job[]>(connection.id, "/v1/jobs", {
    refetchInterval: 5_000,
  });
  const cancel = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `/v1/jobs/${id}`,
  }));
  const active = (jobs.data ?? []).filter(
    (job) => job.status === "running" || job.status === "queued",
  );
  const sync = useMutation({
    mutationFn: async () => unwrap(await commands.syncNow(connection.id)),
    onError: (error) => toast.error(error.message),
  });
  const hasTeams = useTeams().some(
    (team) => team.connectionId === connection.id,
  );
  const disk = status?.disk;
  const capacity = disk
    ? (disk.quotaBytes ??
      (disk.freeBytes != null ? disk.usedBytes + disk.freeBytes : null))
    : null;
  const kindLabel = (job: Job) =>
    ({
      transcribe: t`Transcription`,
      summarize: t`Summary`,
      chat: t`Assistant`,
      embed: t`Search index`,
      video: t`Video`,
      captions: t`Captions`,
    })[job.kind];

  return (
    <div className="flex flex-col gap-8">
      <div className="grid gap-3 sm:grid-cols-3">
        <Stat
          label={t`Disk`}
          value={
            disk ? (
              <>
                {formatBytes(disk.usedBytes)}{" "}
                {capacity != null && (
                  <span className="text-muted-foreground font-normal">
                    <Trans>of {formatBytes(capacity)}</Trans>
                  </span>
                )}
              </>
            ) : (
              "—"
            )
          }
          detail={
            disk && capacity ? (
              <Meter value={disk.usedBytes} max={capacity} />
            ) : null
          }
        />
        <Stat
          label={t`Queue`}
          value={
            status ? (
              <Trans>
                {status.queue.running} running · {status.queue.queued} queued
              </Trans>
            ) : (
              "—"
            )
          }
          detail={
            status && (
              <span className="text-muted-foreground text-xs">
                {status.queue.executor === "run_pod"
                  ? "RunPod"
                  : t`On the server`}
              </span>
            )
          }
        />
        <Stat
          label={t`Last sync`}
          value={timeAgo(connection.lastSyncAt)}
          detail={
            <Button
              variant="link"
              size="sm"
              className="h-auto self-start p-0 text-xs"
              disabled={(!connection.spaceId && !hasTeams) || sync.isPending}
              onClick={() => sync.mutate()}
            >
              <Trans>Sync now</Trans>
            </Button>
          }
        />
      </div>
      {connection.lastError && (
        <p className="text-danger text-xs">{connection.lastError}</p>
      )}
      {connection.kind === "self_hosted" && (
        <PersonalUse connection={connection} />
      )}

      <ServerSection title={<Trans>Processing now</Trans>}>
        <DataTable
          head={[t`Task`, t`Progress`, ""]}
          empty={<Trans>Nothing is running.</Trans>}
          rows={active.map((job) => ({
            key: job.id,
            cells: [
              kindLabel(job),
              job.status === "queued" ? (
                <span className="text-muted-foreground text-xs">
                  <Trans>Queued</Trans>
                </span>
              ) : (
                <div className="flex items-center gap-2">
                  <Meter className="w-32" value={job.progress ?? 0} max={1} />
                  <span className="text-muted-foreground text-xs">
                    {Math.round((job.progress ?? 0) * 100)}%
                  </span>
                </div>
              ),
              <Button
                variant="ghost"
                size="icon"
                className="size-6"
                aria-label={t`Cancel`}
                onClick={() => cancel.mutate(job.id)}
              >
                <X className="size-3.5" />
              </Button>,
            ],
          }))}
        />
      </ServerSection>

      <ServerSection title={<Trans>Models in use</Trans>}>
        <div className="flex flex-col gap-3">
          {(status?.models ?? [])
            .filter((model) => model.inUse)
            .map((model) => (
              <div
                key={`${model.kind}:${model.id}`}
                className="flex items-center justify-between gap-3 text-sm"
              >
                <span>{modelKindLabel(model.kind, t)}</span>
                <code className="text-xs">{model.name}</code>
              </div>
            ))}
        </div>
      </ServerSection>

      {status && status.recentErrors.length > 0 && (
        <ServerSection title={<Trans>Recent errors</Trans>}>
          <ul className="flex flex-col gap-2">
            {status.recentErrors.map((error) => (
              <li
                key={`${error.at}:${error.source}`}
                className="border-border rounded-md border p-2 text-xs"
              >
                <span className="text-muted-foreground">
                  {timeAgo(error.at)} · {error.source}
                </span>
                <p>{error.message}</p>
              </li>
            ))}
          </ul>
        </ServerSection>
      )}
    </div>
  );
}

function modelKindLabel(
  kind: Model["kind"],
  t: ReturnType<typeof useLingui>["t"],
) {
  return {
    transcription: t`Transcription`,
    llm: t`Summary and assistant`,
    embedding: t`Search by meaning`,
  }[kind];
}

function Models({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const admin = isServerAdmin(connection);
  const models = useServerGet<Model[]>(connection.id, "/v1/models", {
    refetchInterval: 5_000,
  });
  const update = useServerMutation<Partial<ServerSettings>>(
    connection.id,
    (body) => ({ method: "PATCH", path: "/v1/settings", body }),
  );
  const pull = useServerMutation<Model>(connection.id, (model) => ({
    method: "POST",
    path: `/v1/models/${model.kind}/${model.id}`,
  }));
  const remove = useServerMutation<Model>(connection.id, (model) => ({
    method: "DELETE",
    path: `/v1/models/${model.kind}/${model.id}`,
  }));
  const use = (model: Model) =>
    update.mutate(
      model.kind === "transcription"
        ? { sttModel: model.id }
        : model.kind === "llm"
          ? { llmModel: model.id }
          : { embeddingModel: model.id },
    );

  return (
    <div className="flex flex-col gap-8">
      <ServerSection title={<Trans>Models</Trans>}>
        <DataTable
          head={[t`Model`, t`State`, t`Runs on`, ""]}
          empty={<Trans>This server lists no models.</Trans>}
          rows={(models.data ?? []).map((model) => ({
            key: `${model.kind}:${model.id}`,
            cells: [
              <div className="flex flex-col">
                <span className="font-medium">{model.name}</span>
                <span className="text-muted-foreground text-xs">
                  {modelKindLabel(model.kind, t)}
                  {model.sizeBytes != null &&
                    ` · ${formatBytes(model.sizeBytes)}`}
                </span>
              </div>,
              model.inUse ? (
                <StatusBadge tone="ok">
                  <Trans>In use</Trans>
                </StatusBadge>
              ) : model.fits === false ? (
                <StatusBadge tone="warn">
                  <Trans>Does not fit this machine</Trans>
                </StatusBadge>
              ) : model.state === "downloading" ? (
                <StatusBadge tone="neutral">
                  {Math.round((model.progress ?? 0) * 100)}%
                </StatusBadge>
              ) : model.state === "installed" ? (
                <StatusBadge tone="neutral">
                  <Trans>Downloaded</Trans>
                </StatusBadge>
              ) : (
                <StatusBadge tone="neutral">
                  <Trans>Available</Trans>
                </StatusBadge>
              ),
              <span className="text-muted-foreground text-xs">
                {model.executor === "run_pod" ? "RunPod" : t`This server`}
              </span>,
              admin && (
                <div className="flex justify-end gap-1">
                  {model.state === "available" && (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => pull.mutate(model)}
                    >
                      <DownloadSimple className="size-3.5" />
                      <Trans>Download</Trans>
                    </Button>
                  )}
                  {model.state === "installed" && !model.inUse && (
                    <>
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={() => use(model)}
                      >
                        <Trans>Use</Trans>
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        className="size-6"
                        aria-label={t`Remove`}
                        onClick={() => remove.mutate(model)}
                      >
                        <Trash className="size-3.5" />
                      </Button>
                    </>
                  )}
                </div>
              ),
            ],
          }))}
        />
      </ServerSection>
    </div>
  );
}

const GB = 1_000_000_000;
const QUOTAS = [10, 50, 100, 300, 1000];
const RETENTION_DAYS = [30, 90, 180, 365];

function Users({
  connection,
  status,
}: {
  connection: Connection;
  status: ServerStatus | undefined;
}) {
  const { t } = useLingui();
  const admin = isServerAdmin(connection);
  const users = useServerGet<User[]>(connection.id, admin ? "/v1/users" : null);
  const settings = useServerGet<ServerSettings>(
    connection.id,
    admin ? "/v1/settings" : null,
  );
  const updateSettings = useServerMutation<Partial<ServerSettings>>(
    connection.id,
    (body) => ({ method: "PATCH", path: "/v1/settings", body }),
  );
  const updateUser = useServerMutation<{
    id: string;
    quotaBytes?: number | null;
  }>(connection.id, ({ id, ...body }) => ({
    method: "PATCH",
    path: `/v1/users/${id}`,
    body,
  }));
  const removeUser = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `/v1/users/${id}`,
  }));
  const invite = useServerMutation<void, PairingCode>(connection.id, () => ({
    method: "POST",
    path: "/v1/pairing-codes",
    body: {
      newUser: {
        role: "member",
        quotaBytes: settings.data?.defaultQuotaBytes ?? null,
      },
    },
  }));

  if (!admin) {
    const disk = status?.disk;
    return (
      <ServerSection title={<Trans>Your usage</Trans>}>
        <SettingRow title={<Trans>Storage</Trans>}>
          {() => (
            <div className="flex w-full flex-col gap-1">
              <Meter value={disk?.usedBytes ?? 0} max={disk?.quotaBytes} />
              <span className="text-muted-foreground text-xs">
                {formatBytes(disk?.usedBytes)}
                {disk?.quotaBytes != null &&
                  ` / ${formatBytes(disk.quotaBytes)}`}
              </span>
            </div>
          )}
        </SettingRow>
        <p className="text-muted-foreground text-xs">
          {connection.kind === "cloud" ? (
            <Trans>Your quota comes from your plan. See Librelog Cloud.</Trans>
          ) : (
            <Trans>The server's owner sets your quota.</Trans>
          )}
        </p>
      </ServerSection>
    );
  }

  const retention = settings.data?.audioRetentionDays;
  return (
    <div className="flex flex-col gap-8">
      <ServerSection title={<Trans>Audio retention</Trans>}>
        <SettingRow
          title={<Trans>Delete audio from the server after</Trans>}
          description={
            <Trans>
              Transcripts, summaries and notes stay. Devices download older
              audio on demand.
            </Trans>
          }
        >
          {(labelProps) => (
            <Select
              value={retention == null ? "never" : String(retention)}
              onValueChange={(value) =>
                updateSettings.mutate({
                  audioRetentionDays: value === "never" ? null : Number(value),
                })
              }
            >
              <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="never">{t`Never`}</SelectItem>
                {RETENTION_DAYS.map((days) => (
                  <SelectItem key={days} value={String(days)}>
                    {t`${days} days`}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </SettingRow>
      </ServerSection>

      <ServerSection
        title={<Trans>Users</Trans>}
        description={
          settings.data?.defaultQuotaBytes != null ? (
            <Trans>
              Default quota for new users:{" "}
              {formatBytes(settings.data.defaultQuotaBytes)}
            </Trans>
          ) : undefined
        }
        action={
          <Button variant="outline" size="sm" onClick={() => invite.mutate()}>
            <Trans>Invite person</Trans>
          </Button>
        }
      >
        {invite.data && (
          <div className="flex flex-col gap-1.5">
            <p className="text-muted-foreground text-xs">
              <Trans>
                Send this code to the person. They enter it in Servers → Add
                server, with this server's address. It expires in 15 minutes.
              </Trans>
            </p>
            <CopyField value={invite.data.code} />
          </div>
        )}
        <DataTable
          head={[t`Person`, t`Role`, t`Usage`, t`Quota`, ""]}
          rows={(users.data ?? [])
            .filter((user) => !user.disabled)
            .map((user) => ({
              key: user.id,
              cells: [
                <div className="flex flex-col">
                  <span className="font-medium">{user.name}</span>
                  {user.id === connection.user.id && (
                    <span className="text-muted-foreground text-xs">
                      <Trans>You</Trans>
                    </span>
                  )}
                </div>,
                { owner: t`Owner`, admin: t`Admin`, member: t`Member` }[
                  user.role
                ],
                <div className="flex w-32 flex-col gap-1">
                  <Meter value={user.usedBytes} max={user.quotaBytes} />
                  <span className="text-muted-foreground text-xs">
                    {formatBytes(user.usedBytes)}
                  </span>
                </div>,
                <Select
                  value={
                    user.quotaBytes == null
                      ? "none"
                      : String(Math.round(user.quotaBytes / GB))
                  }
                  onValueChange={(value) =>
                    updateUser.mutate({
                      id: user.id,
                      quotaBytes: value === "none" ? null : Number(value) * GB,
                    })
                  }
                >
                  <SelectTrigger className="h-7 w-28">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="none">{t`No limit`}</SelectItem>
                    {QUOTAS.map((gb) => (
                      <SelectItem key={gb} value={String(gb)}>
                        {gb} GB
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>,
                user.role !== "owner" && user.id !== connection.user.id && (
                  <Button
                    variant="ghost"
                    size="sm"
                    className="text-danger"
                    onClick={() => removeUser.mutate(user.id)}
                  >
                    <Trans>Remove</Trans>
                  </Button>
                ),
              ],
            }))}
        />
      </ServerSection>
    </div>
  );
}

function Devices({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const devices = useServerGet<Device[]>(connection.id, "/v1/devices");
  const revoke = useServerMutation<string>(
    connection.id,
    (id) => ({ method: "DELETE", path: `/v1/devices/${id}` }),
    { success: t`Device revoked` },
  );
  const code = useServerMutation<void, PairingCode>(connection.id, () => ({
    method: "POST",
    path: "/v1/pairing-codes",
    body: { newUser: null },
  }));
  const list = devices.data ?? [];

  return (
    <ServerSection
      title={
        list.length === 1 ? (
          <Trans>1 paired device</Trans>
        ) : (
          <Trans>{list.length} paired devices</Trans>
        )
      }
      action={
        <Button variant="outline" size="sm" onClick={() => code.mutate()}>
          <Trans>Pair new device</Trans>
        </Button>
      }
    >
      <DataTable
        head={[t`Device`, t`Last seen`, ""]}
        rows={list.map((device) => ({
          key: device.id,
          cells: [
            <div className="flex items-center gap-2">
              <span className="font-medium">{device.name}</span>
              {device.id === connection.deviceId && (
                <StatusBadge tone="neutral">
                  <Trans>This one</Trans>
                </StatusBadge>
              )}
              <span className="text-muted-foreground text-xs">
                {device.platform}
              </span>
            </div>,
            device.id === connection.deviceId
              ? t`Now`
              : timeAgo(device.lastSeenAt),
            device.id !== connection.deviceId && (
              <Button
                variant="ghost"
                size="sm"
                className="text-danger"
                onClick={() => revoke.mutate(device.id)}
              >
                <Trans>Revoke</Trans>
              </Button>
            ),
          ],
        }))}
      />
      {code.data && (
        <div className="flex flex-col gap-1.5">
          <p className="text-muted-foreground text-xs">
            <Trans>
              To pair another computer, open Settings → Servers on it and enter
              this code with the address {connection.url}. It expires in 15
              minutes.
            </Trans>
          </p>
          <CopyField value={code.data.code} />
        </div>
      )}
    </ServerSection>
  );
}

/** Whose server it is, which decides whether personal notes may go there. */
function PersonalUse({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const personal = connection.personal !== false;
  const change = useMutation({
    mutationFn: async (allowed: boolean) =>
      unwrap(await commands.setPersonalUse(connection.id, allowed)),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["servers"] }),
    onError: (error) => toast.error(error.message),
  });
  return (
    <ServerSection title={<Trans>Whose server is this</Trans>}>
      <SettingRow
        title={personal ? <Trans>It's mine</Trans> : <Trans>A company's</Trans>}
        description={
          personal ? (
            <Trans>
              Your personal notes, dictations and captures may go to this
              server.
            </Trans>
          ) : (
            <Trans>
              Nothing personal goes to this server. Only notes in the company's
              spaces do.
            </Trans>
          )
        }
        controlWidth="content"
      >
        {() => (
          <Segmented
            value={personal ? "mine" : "company"}
            onChange={async (next) => {
              if ((next === "mine") === personal) return;
              const sure =
                next === "company"
                  ? !connection.spaceId ||
                    (await ask(
                      t`Your personal notes stop syncing with ${connection.name}. What was already sent stays on it until you delete it.`,
                      { kind: "warning" },
                    ))
                  : await ask(
                      t`Whoever runs ${connection.name} may be able to read what you send there. Allow your personal notes, dictations and captures to go to it?`,
                      { kind: "warning" },
                    );
              if (sure) change.mutate(next === "mine");
            }}
            options={[
              { value: "mine", label: t`My own` },
              { value: "company", label: t`A company's` },
            ]}
          />
        )}
      </SettingRow>
    </ServerSection>
  );
}

function Updates({
  connection,
  status,
  onRemoved,
}: {
  connection: Connection;
  status: ServerStatus | undefined;
  onRemoved: () => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const admin = isServerAdmin(connection);
  const update = status?.update;
  const trigger = useServerMutation<void>(
    connection.id,
    () => ({ method: "POST", path: "/v1/update" }),
    { success: t`The server is updating. It will be back in a minute.` },
  );
  const rename = useMutation({
    mutationFn: async (name: string) =>
      unwrap(await commands.rename(connection.id, name)),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY }),
    onError: (error) => toast.error(error.message),
  });
  const disconnect = useMutation({
    mutationFn: async () => unwrap(await commands.disconnect(connection.id)),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY });
      onRemoved();
    },
    onError: (error) => toast.error(error.message),
  });
  const erase = useMutation({
    mutationFn: async () => {
      await unwrap(
        await commands.request(
          connection.id,
          "DELETE",
          `/v1/users/${connection.user.id}`,
          null,
        ),
      );
      await unwrap(await commands.disconnect(connection.id));
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY });
      onRemoved();
    },
    onError: (error) => toast.error(error.message),
  });
  const form = useForm({
    defaultValues: { name: connection.name },
    onSubmit: ({ value }) => {
      if (value.name.trim() !== connection.name) rename.mutate(value.name);
    },
  });

  return (
    <div className="flex flex-col gap-8">
      {connection.kind === "self_hosted" && (
        <ServerSection title={<Trans>Version</Trans>}>
          {update?.latest && update.latest !== update.current ? (
            <SettingRow
              title={<Trans>librelog-server {update.latest} available</Trans>}
              description={<Trans>You are on {update.current}.</Trans>}
              controlWidth="content"
            >
              {() =>
                admin && update.canSelfUpdate ? (
                  <Button
                    onClick={() => trigger.mutate()}
                    disabled={trigger.isPending}
                  >
                    <ArrowsClockwise className="size-3.5" />
                    <Trans>Update now</Trans>
                  </Button>
                ) : null
              }
            </SettingRow>
          ) : (
            <p className="text-muted-foreground text-sm">
              {update ? (
                <Trans>
                  librelog-server {update.current} is the latest version.
                </Trans>
              ) : (
                <Trans>This server does not check for updates.</Trans>
              )}
            </p>
          )}
          {update && (
            <>
              <CopyField
                icon={<Code className="text-muted-foreground size-3.5" />}
                value={update.command}
              />
              <p className="text-muted-foreground text-xs">
                <Trans>
                  The update button shows when the server runs in Docker with
                  Watchtower set up. Otherwise, run the command above.
                </Trans>
              </p>
            </>
          )}
        </ServerSection>
      )}
      <MoveServer connection={connection} />
      <ServerSection title={<Trans>This server</Trans>}>
        <SettingRow title={<Trans>Name</Trans>}>
          {(labelProps) => (
            <form.Field name="name">
              {(field) => (
                <Input
                  {...labelProps}
                  className={SETTING_CONTROL_CLASS}
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                  onBlur={() => void form.handleSubmit()}
                />
              )}
            </form.Field>
          )}
        </SettingRow>
        <SettingRow
          title={<Trans>Disconnect this device</Trans>}
          description={
            <Trans>
              Notes stay on this computer. You can pair again later.
            </Trans>
          }
          controlWidth="content"
        >
          {() => (
            <Button
              variant="outline"
              onClick={() => disconnect.mutate()}
              disabled={disconnect.isPending}
            >
              <Trans>Disconnect</Trans>
            </Button>
          )}
        </SettingRow>
        {connection.user.role !== "owner" && (
          <SettingRow
            title={<Trans>Delete my data from the server</Trans>}
            description={
              <Trans>
                Removes your account, notes, audio and versions from this
                server. Notes stay on this computer. This cannot be undone.
              </Trans>
            }
            controlWidth="content"
          >
            {() => (
              <Button
                variant="destructive"
                disabled={erase.isPending}
                onClick={async () => {
                  if (
                    await ask(
                      t`Delete your data from ${connection.name}? This cannot be undone.`,
                      { kind: "warning" },
                    )
                  )
                    erase.mutate();
                }}
              >
                <Trans>Delete</Trans>
              </Button>
            )}
          </SettingRow>
        )}
      </ServerSection>
    </div>
  );
}
