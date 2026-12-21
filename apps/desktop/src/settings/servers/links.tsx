import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import {
  commands,
  type Connection,
  type Publication,
  type Space,
} from "@anlg/plugin-server";
import {
  LockKey,
  MagnifyingGlass,
  UploadSimple,
  UsersThree,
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
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  formatDate,
  serverKey,
  serverRequest,
  unwrap,
  useConnections,
  useServerGet,
} from "./api";
import { ServerFiles } from "./files";
import { KindIcon } from "./kind-icon";
import { SharedLinks } from "./shared-links";
import {
  CopyField,
  DataTable,
  Segmented,
  ServerSection,
  StatusBadge,
} from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";

type Entry = { connection: Connection; publication: Publication };

const DAY = 24 * 60 * 60 * 1000;

type View = "links" | "shared" | "files";

export function SettingsLinks() {
  const { t } = useLingui();
  const [view, setView] = useState<View>("links");
  const { data: connections = [] } = useConnections();
  if (connections.length === 0) {
    return (
      <div className="flex flex-col gap-6">
        <SettingsPageTitle title={<Trans>Links and files</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Add a server in Settings → Servers to keep screenshots and
            recordings in the cloud and share them as links.
          </Trans>
        </p>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-6">
      <SettingsPageTitle title={<Trans>Links and files</Trans>} />
      <Segmented
        value={view}
        onChange={setView}
        options={[
          { value: "links", label: t`My links` },
          { value: "shared", label: t`Shared with me` },
          { value: "files", label: t`Files` },
        ]}
      />
      {view === "links" && <OwnLinks />}
      {view === "shared" && <SharedLinks />}
      {view === "files" && <ServerFiles />}
    </div>
  );
}

function OwnLinks() {
  const { t } = useLingui();
  const { data: connections = [] } = useConnections();
  const [query, setQuery] = useState("");
  const [server, setServer] = useState("all");
  const [openId, setOpenId] = useState<string | null>(null);
  const results = useQueries({
    queries: connections.map((connection) => ({
      queryKey: serverKey(connection.id, "/v1/publications"),
      queryFn: () =>
        serverRequest<Publication[]>(connection.id, "GET", "/v1/publications"),
    })),
  });
  const entries: Entry[] = connections
    .flatMap((connection, index) =>
      (results[index]?.data ?? []).map((publication) => ({
        connection,
        publication,
      })),
    )
    .filter(
      ({ connection, publication }) =>
        (server === "all" || server === connection.id) &&
        `${publication.title ?? ""} ${publication.slug}`
          .toLowerCase()
          .includes(query.toLowerCase()),
    )
    .sort((a, b) => b.publication.createdAt - a.publication.createdAt);
  const open = entries.find((entry) => entry.publication.id === openId);

  if (open) {
    return (
      <LinkSettings
        connection={open.connection}
        publication={open.publication}
        onBack={() => setOpenId(null)}
      />
    );
  }

  return (
    <>
      <div className="flex items-center gap-2">
        <div className="relative flex-1">
          <MagnifyingGlass className="text-muted-foreground absolute top-1/2 left-2 size-3.5 -translate-y-1/2" />
          <Input
            className="h-7 pl-7"
            placeholder={t`Search links…`}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
        {connections.length > 1 && (
          <Select value={server} onValueChange={setServer}>
            <SelectTrigger className="h-7 w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t`All servers`}</SelectItem>
              {connections.map((connection) => (
                <SelectItem key={connection.id} value={connection.id}>
                  {connection.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </div>
      <DataTable
        head={[t`File`, t`Views`, t`Protection`, t`Created`]}
        empty={
          <Trans>
            Nothing published yet. After a screenshot or recording, choose Copy
            link.
          </Trans>
        }
        rows={entries.map(({ publication }) => ({
          key: publication.id,
          cells: [
            <button
              type="button"
              className="flex items-center gap-2 text-left"
              onClick={() => setOpenId(publication.id)}
            >
              <KindIcon kind={publication.kind} />
              <span className="flex flex-col">
                <span className="font-medium hover:underline">
                  {publication.title ?? publication.slug}
                </span>
                {publication.url && (
                  <span className="text-muted-foreground font-mono text-xs">
                    {publication.url.replace(/^https?:\/\//, "")}
                  </span>
                )}
              </span>
            </button>,
            publication.views,
            <Protection publication={publication} />,
            formatDate(publication.createdAt),
          ],
        }))}
      />
    </>
  );
}

function Protection({ publication }: { publication: Publication }) {
  const { t } = useLingui();
  if (publication.revokedAt || publication.status === "taken_down")
    return (
      <StatusBadge tone="danger">
        <Trans>Revoked</Trans>
      </StatusBadge>
    );
  if (publication.status === "failed")
    return (
      <StatusBadge tone="danger">
        <Trans>Failed</Trans>
      </StatusBadge>
    );
  if (publication.status !== "ready")
    return (
      <StatusBadge tone="neutral">
        <Trans>Processing</Trans>
      </StatusBadge>
    );
  if (publication.hasPassword)
    return (
      <span className="flex items-center gap-1 text-xs">
        <LockKey className="size-3.5" />
        <Trans>Password</Trans>
      </span>
    );
  if (publication.audience === "members")
    return (
      <span className="flex items-center gap-1 text-xs">
        <UsersThree className="size-3.5" />
        <Trans>Members only</Trans>
      </span>
    );
  if (publication.expiresAt) {
    const days = Math.max(
      0,
      Math.ceil((publication.expiresAt - Date.now()) / DAY),
    );
    return (
      <span className="text-muted-foreground text-xs">
        {t`Expires in ${days} days`}
      </span>
    );
  }
  return <span className="text-muted-foreground text-xs">—</span>;
}

const EXPIRY_DAYS = [1, 7, 30, 90];

function LinkSettings({
  connection,
  publication,
  onBack,
}: {
  connection: Connection;
  publication: Publication;
  onBack: () => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const path = `/v1/publications/${publication.id}`;
  const spaces = useServerGet<Space[]>(connection.id, "/v1/spaces");
  const update = useMutation({
    mutationFn: (body: Record<string, unknown>) =>
      serverRequest<Publication>(connection.id, "PATCH", path, {
        title: null,
        allowDownload: null,
        allowComments: null,
        replaceFileId: null,
        revoked: null,
        ...body,
      }),
    onSuccess: () =>
      queryClient.invalidateQueries({
        queryKey: serverKey(connection.id, "/v1/publications"),
      }),
    onError: (error) => toast.error(error.message),
  });
  const replace = useMutation({
    mutationFn: async () => {
      const file = await pickFile({ multiple: false, directory: false });
      if (!file) return;
      const mime =
        publication.kind === "video"
          ? "video/mp4"
          : publication.kind === "gif"
            ? "image/gif"
            : publication.kind === "audio"
              ? "audio/mpeg"
              : "image/png";
      const info = await unwrap(
        await commands.uploadFile(connection.id, file, "capture", mime, null),
      );
      await update.mutateAsync({ replaceFileId: info.id });
      toast.success(t`File replaced. The link stays the same.`);
    },
    onError: (error) => toast.error(error.message),
  });
  const form = useForm({
    defaultValues: {
      title: publication.title ?? "",
      summary: publication.summary ?? "",
      password: "",
      maxViews: publication.maxViews?.toString() ?? "",
    },
  });
  const revoked = !!publication.revokedAt;
  const expiry = publication.expiresAt
    ? String(
        EXPIRY_DAYS.find(
          (days) =>
            Math.abs(
              publication.createdAt + days * DAY - publication.expiresAt!,
            ) < DAY,
        ) ?? "custom",
      )
    : "never";

  return (
    <div className="flex flex-col gap-8">
      <button
        type="button"
        onClick={onBack}
        className="text-muted-foreground hover:text-foreground self-start text-xs"
      >
        ← <Trans>My links</Trans>
      </button>
      <div className="flex items-start gap-3">
        <KindIcon kind={publication.kind} />
        <div className="flex min-w-0 flex-1 flex-col gap-2">
          <h2 className="text-lg font-semibold">
            {publication.title ?? publication.slug}
          </h2>
          <span className="text-muted-foreground text-xs">
            {publication.durationMs != null &&
              `${Math.round(publication.durationMs / 1000)} s · `}
            {publication.views === 1
              ? t`1 view`
              : t`${publication.views} views`}{" "}
            · {connection.name}
          </span>
          {publication.url && <CopyField value={publication.url} />}
        </div>
      </div>

      <ServerSection title={<Trans>Access</Trans>}>
        <SettingRow
          title={<Trans>Who can open it</Trans>}
          description={
            publication.audience === "members" ? (
              <Trans>
                Members of the space, signed in to Librelog. Anyone else sees
                that the link is private.
              </Trans>
            ) : (
              <Trans>Anyone with the link, without signing in.</Trans>
            )
          }
        >
          {(labelProps) => (
            <Select
              value={
                publication.audience === "members"
                  ? (publication.spaceId ?? "anyone")
                  : "anyone"
              }
              onValueChange={(value) =>
                update.mutate(
                  value === "anyone"
                    ? { audience: "anyone" }
                    : { audience: "members", spaceId: value },
                )
              }
            >
              <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="anyone">{t`Anyone with the link`}</SelectItem>
                {(spaces.data ?? []).map((space) => (
                  <SelectItem key={space.id} value={space.id}>
                    {t`Members of ${space.name}`}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </SettingRow>
        <SettingRow
          title={<Trans>Password</Trans>}
          description={
            publication.hasPassword ? (
              <Trans>This link asks for a password.</Trans>
            ) : (
              <Trans>Asked before the link opens.</Trans>
            )
          }
        >
          {(labelProps) => (
            <form.Field name="password">
              {(field) => (
                <div className="flex w-full gap-1">
                  <Input
                    {...labelProps}
                    type="password"
                    className={SETTING_CONTROL_CLASS}
                    placeholder={publication.hasPassword ? "••••••" : t`None`}
                    value={field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                    onBlur={() => {
                      if (field.state.value) {
                        update.mutate({ password: field.state.value });
                        field.handleChange("");
                      }
                    }}
                  />
                  {publication.hasPassword && (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => update.mutate({ password: null })}
                    >
                      <Trans>Remove</Trans>
                    </Button>
                  )}
                </div>
              )}
            </form.Field>
          )}
        </SettingRow>
        <SettingRow title={<Trans>Expires</Trans>}>
          {(labelProps) => (
            <Select
              value={expiry}
              onValueChange={(value) =>
                update.mutate({
                  expiresAt:
                    value === "never" ? null : Date.now() + Number(value) * DAY,
                })
              }
            >
              <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="never">{t`Never`}</SelectItem>
                {EXPIRY_DAYS.map((days) => (
                  <SelectItem key={days} value={String(days)}>
                    {t`In ${days} days`}
                  </SelectItem>
                ))}
                {expiry === "custom" && (
                  <SelectItem value="custom">
                    {formatDate(publication.expiresAt)}
                  </SelectItem>
                )}
              </SelectContent>
            </Select>
          )}
        </SettingRow>
        <SettingRow title={<Trans>View limit</Trans>}>
          {(labelProps) => (
            <form.Field name="maxViews">
              {(field) => (
                <Input
                  {...labelProps}
                  inputMode="numeric"
                  className={SETTING_CONTROL_CLASS}
                  placeholder={t`No limit`}
                  value={field.state.value}
                  onChange={(event) =>
                    field.handleChange(event.target.value.replace(/\D/g, ""))
                  }
                  onBlur={() =>
                    update.mutate({
                      maxViews: field.state.value
                        ? Number(field.state.value)
                        : null,
                    })
                  }
                />
              )}
            </form.Field>
          )}
        </SettingRow>
        <SettingSwitchRow
          title={<Trans>Allow download</Trans>}
          checked={publication.allowDownload}
          onChange={(allowDownload) => update.mutate({ allowDownload })}
        />
        <SettingSwitchRow
          title={<Trans>Time-stamped comments</Trans>}
          checked={publication.allowComments}
          onChange={(allowComments) => update.mutate({ allowComments })}
        />
      </ServerSection>

      <ServerSection title={<Trans>Content</Trans>}>
        <form.Field name="title">
          {(field) => (
            <div className="flex flex-col gap-1.5">
              <label className="text-xs font-medium">
                <Trans>Title</Trans>
              </label>
              <Input
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
                onBlur={() =>
                  field.state.value !== (publication.title ?? "") &&
                  update.mutate({ title: field.state.value })
                }
              />
            </div>
          )}
        </form.Field>
        {publication.summary && (
          <div className="flex flex-col gap-1.5">
            <label className="text-xs font-medium">
              <Trans>Summary made by the server</Trans>
            </label>
            <Textarea readOnly value={publication.summary} rows={3} />
          </div>
        )}
        {publication.chapters.length > 0 && (
          <div className="flex flex-col gap-1">
            <span className="text-xs font-medium">
              <Trans>Chapters</Trans>
            </span>
            {publication.chapters.map((chapter) => (
              <span key={chapter.startMs} className="text-xs">
                <span className="text-muted-foreground font-mono">
                  {formatClock(chapter.startMs)}
                </span>{" "}
                {chapter.title}
              </span>
            ))}
          </div>
        )}
        <SettingRow
          title={<Trans>Replace the file</Trans>}
          description={<Trans>The link stays the same.</Trans>}
          controlWidth="content"
        >
          {() => (
            <Button
              variant="outline"
              disabled={replace.isPending || revoked}
              onClick={() => replace.mutate()}
            >
              <UploadSimple className="size-3.5" />
              <Trans>Choose file</Trans>
            </Button>
          )}
        </SettingRow>
      </ServerSection>

      <SettingRow
        title={<Trans>Revoke link</Trans>}
        description={
          <Trans>
            Deletes the public copy. Whoever opens the link sees that it no
            longer exists.
          </Trans>
        }
        controlWidth="content"
      >
        {() => (
          <Button
            variant="destructive"
            disabled={revoked || update.isPending}
            onClick={() => update.mutate({ revoked: true })}
          >
            {revoked ? <Trans>Revoked</Trans> : <Trans>Revoke</Trans>}
          </Button>
        )}
      </SettingRow>
    </div>
  );
}

function formatClock(ms: number) {
  const total = Math.floor(ms / 1000);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}
