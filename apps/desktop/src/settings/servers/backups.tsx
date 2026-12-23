import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import type {
  Backup,
  BackupSettings,
  Connection,
  ServerSettings,
} from "@anlg/plugin-server";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { formatBytes, timeAgo, useServerGet, useServerMutation } from "./api";
import { DataTable, ServerSection } from "./ui";

import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";

const DEFAULT_KEEP = 7;

export function Backups({ connection }: { connection: Connection }) {
  const settings = useServerGet<ServerSettings>(connection.id, "/v1/settings");
  if (!settings.data) return null;
  return (
    <BackupsForm
      key={String(!!settings.data.backup)}
      connection={connection}
      saved={settings.data.backup ?? null}
    />
  );
}

function BackupsForm({
  connection,
  saved,
}: {
  connection: Connection;
  saved: BackupSettings | null;
}) {
  const { t } = useLingui();
  const backups = useServerGet<Backup[]>(
    connection.id,
    saved ? "/v1/backups" : null,
  );
  const update = useServerMutation<BackupSettings>(
    connection.id,
    (backup) => ({ method: "PATCH", path: "/v1/settings", body: { backup } }),
    { success: t`Saved` },
  );
  const run = useServerMutation<void>(
    connection.id,
    () => ({ method: "POST", path: "/v1/backups", body: {} }),
    { success: t`Backup done` },
  );
  const form = useForm({
    defaultValues: {
      enabled: saved?.enabled ?? true,
      endpoint: saved?.endpoint ?? "",
      region: saved?.region ?? "",
      bucket: saved?.bucket ?? "",
      prefix: saved?.prefix ?? "",
      accessKeyId: saved?.accessKeyId ?? "",
      secretAccessKey: "",
      keep: String(saved?.keep ?? DEFAULT_KEEP),
    },
    onSubmit: ({ value }) => {
      const text = (field: string) => field.trim() || null;
      update.mutate({
        enabled: value.enabled,
        endpoint: text(value.endpoint),
        region: text(value.region),
        bucket: value.bucket.trim(),
        prefix: text(value.prefix),
        accessKeyId: text(value.accessKeyId),
        secretAccessKey: text(value.secretAccessKey),
        keep: Number(value.keep) || DEFAULT_KEEP,
        lastBackupAt: null,
        lastError: null,
      });
    },
  });
  const field = (
    name:
      | "endpoint"
      | "region"
      | "bucket"
      | "prefix"
      | "accessKeyId"
      | "secretAccessKey"
      | "keep",
    title: React.ReactNode,
    placeholder: string,
  ) => (
    <SettingRow title={title}>
      {(labelProps) => (
        <form.Field name={name}>
          {(input) => (
            <Input
              {...labelProps}
              type={name === "secretAccessKey" ? "password" : "text"}
              inputMode={name === "keep" ? "numeric" : undefined}
              autoComplete="off"
              spellCheck={false}
              className={SETTING_CONTROL_CLASS}
              placeholder={placeholder}
              value={input.state.value}
              onChange={(event) =>
                input.handleChange(
                  name === "keep"
                    ? event.target.value.replace(/\D/g, "")
                    : event.target.value,
                )
              }
            />
          )}
        </form.Field>
      )}
    </SettingRow>
  );

  return (
    <div className="flex flex-col gap-8">
      <form
        className="flex flex-col gap-6"
        onSubmit={(event) => {
          event.preventDefault();
          void form.handleSubmit();
        }}
      >
        <ServerSection
          title={<Trans>Daily backup</Trans>}
          description={
            <Trans>
              The database and every file, in any S3-compatible bucket, such as
              Cloudflare R2, Backblaze B2 or AWS S3. Use a different provider
              from where the server runs.
            </Trans>
          }
        >
          <form.Field name="enabled">
            {(input) => (
              <SettingSwitchRow
                title={<Trans>Back up every day</Trans>}
                checked={input.state.value}
                onChange={input.handleChange}
              />
            )}
          </form.Field>
          {field("endpoint", <Trans>Endpoint</Trans>, "https://s3.example.com")}
          {field("region", <Trans>Region</Trans>, "auto")}
          {field("bucket", <Trans>Bucket</Trans>, "librelog-backup")}
          {field("prefix", <Trans>Folder in the bucket</Trans>, t`Optional`)}
          {field("accessKeyId", <Trans>Access key</Trans>, "")}
          {field(
            "secretAccessKey",
            <Trans>Secret key</Trans>,
            saved ? "••••••••" : "",
          )}
          {field("keep", <Trans>Backups to keep</Trans>, String(DEFAULT_KEEP))}
        </ServerSection>
        <form.Subscribe selector={(state) => state.values.bucket.trim()}>
          {(bucket) => (
            <Button
              type="submit"
              className="self-start"
              disabled={!bucket || update.isPending}
            >
              <Trans>Save</Trans>
            </Button>
          )}
        </form.Subscribe>
      </form>

      {saved && (
        <ServerSection
          title={<Trans>Backups made</Trans>}
          action={
            <Button
              variant="outline"
              size="sm"
              disabled={run.isPending}
              onClick={() => run.mutate()}
            >
              {run.isPending ? (
                <Trans>Backing up…</Trans>
              ) : (
                <Trans>Back up now</Trans>
              )}
            </Button>
          }
        >
          {saved.lastError && (
            <p role="alert" className="text-danger text-xs">
              {saved.lastError}
            </p>
          )}
          <DataTable
            head={[t`When`, t`Files`, t`Size`]}
            empty={
              backups.isError ? backups.error.message : <Trans>None yet.</Trans>
            }
            rows={(backups.data ?? []).map((backup) => ({
              key: backup.id,
              cells: [
                timeAgo(backup.createdAt),
                backup.files.toLocaleString(),
                formatBytes(backup.sizeBytes),
              ],
            }))}
          />
        </ServerSection>
      )}
    </div>
  );
}
