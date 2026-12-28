import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { downloadDir } from "@tauri-apps/api/path";
import { open as selectFiles } from "@tauri-apps/plugin-dialog";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import {
  commands as libraryCommands,
  type ImportPreview,
  type ImportProgress,
  type Service,
} from "@anlg/plugin-library";
import { commands as store2Commands } from "@anlg/plugin-store2";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { ImportAppsDialog } from "./import-apps-dialog";
import { ImportDictationsRow } from "./import-dictations";
import {
  ImportTextReplacementsRow,
  ImportVocabularyRow,
} from "./import-vocabulary";
import { JobProgress } from "./job-progress";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { SettingRow } from "~/settings/setting-row";
import { unwrap } from "~/shared/unwrap";

const EXTENSIONS = [
  "txt",
  "md",
  "markdown",
  "docx",
  "pdf",
  "srt",
  "vtt",
  "html",
  "json",
  "zip",
];
const SECRET_SCOPE = "import-api-keys";

/** Brings in notes and transcripts from other apps, chosen from a list first. */
export function ImportAppsSettings() {
  const { t } = useLingui();
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [preview, setPreview] = useState<{
    preview: ImportPreview;
    apiKey: string | null;
  } | null>(null);

  const read = async (
    start: (
      events: Channel<ImportProgress>,
    ) => ReturnType<typeof libraryCommands.previewImportFiles>,
    apiKey: string | null,
  ) => {
    const events = new Channel<ImportProgress>();
    events.onmessage = setProgress;
    setProgress({ done: 0, total: 0 });
    try {
      const found = unwrap(await start(events));
      if (found) setPreview({ preview: found, apiKey });
    } finally {
      setProgress(null);
    }
  };
  const chooseFiles = useMutation({
    mutationFn: async (directory: boolean) => {
      const selected = await selectFiles({
        title: t`Import notes and transcripts`,
        multiple: true,
        directory,
        defaultPath: await downloadDir(),
        filters: directory
          ? undefined
          : [{ name: t`Notes and transcripts`, extensions: EXTENSIONS }],
      });
      const paths = [selected ?? []].flat();
      if (paths.length === 0) return;
      await read(
        (events) => libraryCommands.previewImportFiles(paths, events),
        null,
      );
    },
  });
  const connect = useMutation({
    mutationFn: ({ service, apiKey }: { service: Service; apiKey: string }) =>
      read(
        (events) =>
          libraryCommands.previewImportService(service, apiKey, events),
        apiKey,
      ),
  });
  const readNotes = useMutation({
    mutationFn: () => read(() => libraryCommands.previewAppleNotes(), null),
  });
  const busy =
    chooseFiles.isPending || connect.isPending || readNotes.isPending;
  const error = chooseFiles.error ?? connect.error ?? readNotes.error;
  const reset = () => {
    chooseFiles.reset();
    connect.reset();
    readNotes.reset();
  };

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        id="import-apps"
        title={<Trans>Import from other apps</Trans>}
        description={
          <Trans>
            Text, Markdown, HTML, Word, PDF and subtitle files, the ZIP file
            Otter or Notion sends when you export everything, or the JSON files
            of MacWhisper. You choose what to import from a list, and importing
            the same file twice adds nothing.
          </Trans>
        }
      >
        {() => (
          <div className="flex w-full gap-2">
            <Button
              type="button"
              variant="outline"
              className="h-9 flex-1 justify-center"
              disabled={busy}
              onClick={() => {
                reset();
                chooseFiles.mutate(false);
              }}
            >
              <Trans>Files…</Trans>
            </Button>
            <Button
              type="button"
              variant="outline"
              className="h-9 flex-1 justify-center"
              disabled={busy}
              onClick={() => {
                reset();
                chooseFiles.mutate(true);
              }}
            >
              <Trans>Folder…</Trans>
            </Button>
          </div>
        )}
      </SettingRow>
      <ServiceRow
        service="granola"
        name="Granola"
        description={
          <Trans>
            Paste an API key from Granola, under Connect → Personal API keys. It
            needs a paid Granola plan and reads notes that have a summary.
          </Trans>
        }
        busy={busy}
        onImport={(apiKey) => {
          reset();
          connect.mutate({ service: "granola", apiKey });
        }}
      />
      <ServiceRow
        service="fireflies"
        name="Fireflies"
        description={
          <Trans>
            Paste the API key from Fireflies, under Settings → Developer
            settings.
          </Trans>
        }
        busy={busy}
        onImport={(apiKey) => {
          reset();
          connect.mutate({ service: "fireflies", apiKey });
        }}
      />
      {platform() === "macos" && (
        <SettingRow
          id="import-apple-notes"
          title={<Trans>Apple Notes</Trans>}
          description={
            <Trans>
              Reads the notes in the Notes app, without their pictures and
              attachments. Locked notes stay out. macOS asks for permission
              first.
            </Trans>
          }
        >
          {() => (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full justify-center"
              disabled={busy}
              onClick={() => {
                reset();
                readNotes.mutate();
              }}
            >
              <Trans>Import…</Trans>
            </Button>
          )}
        </SettingRow>
      )}
      {progress && (
        <JobProgress
          label={
            readNotes.isPending
              ? t`Reading your notes…`
              : progress.total > 0
                ? t`Reading ${progress.done} of ${progress.total}…`
                : t`Looking for meetings: ${progress.done} found…`
          }
          done={progress.done}
          total={progress.total}
        />
      )}
      {error && (
        <p role="alert" className="text-danger text-xs">
          {localizeExternalMessage(error.message)}
        </p>
      )}
      <ImportDictationsRow />
      <ImportVocabularyRow />
      {platform() === "macos" && <ImportTextReplacementsRow />}
      <ImportAppsDialog found={preview} onClose={() => setPreview(null)} />
    </div>
  );
}

function ServiceRow({
  service,
  name,
  description,
  busy,
  onImport,
}: {
  service: Service;
  name: string;
  description: React.ReactNode;
  busy: boolean;
  onImport: (apiKey: string) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const queryKey = ["import-api-key", service];
  const saved = useQuery({
    queryKey,
    queryFn: async () =>
      unwrap(await store2Commands.getSecret(SECRET_SCOPE, service)),
  });
  const save = useMutation({
    mutationFn: async (apiKey: string | null) => {
      unwrap(
        apiKey
          ? await store2Commands.setSecret(SECRET_SCOPE, service, apiKey)
          : await store2Commands.deleteSecret(SECRET_SCOPE, service),
      );
      return apiKey;
    },
    onSuccess: (apiKey) => {
      queryClient.setQueryData(queryKey, apiKey);
      form.reset();
      if (apiKey) onImport(apiKey);
    },
  });
  const form = useForm({
    defaultValues: { apiKey: "" },
    onSubmit: ({ value }) => save.mutate(value.apiKey.trim()),
  });

  return (
    <SettingRow title={name} description={description}>
      {(labelProps) => (
        <div className="flex w-full flex-col gap-1">
          {saved.data ? (
            <div className="flex w-full gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="flex-1 justify-center"
                disabled={busy || save.isPending}
                onClick={() => onImport(saved.data!)}
              >
                <Trans>Import…</Trans>
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy || save.isPending}
                onClick={() => save.mutate(null)}
              >
                <Trans>Remove key</Trans>
              </Button>
            </div>
          ) : (
            <form
              className="flex w-full gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                event.stopPropagation();
                void form.handleSubmit();
              }}
            >
              <form.Field name="apiKey">
                {(field) => (
                  <>
                    <Input
                      {...labelProps}
                      type="password"
                      autoComplete="off"
                      className="h-7"
                      placeholder={t`API key`}
                      value={field.state.value}
                      onChange={(event) =>
                        field.handleChange(event.target.value)
                      }
                    />
                    <Button
                      type="submit"
                      size="sm"
                      className="h-7"
                      disabled={
                        busy ||
                        save.isPending ||
                        field.state.value.trim() === ""
                      }
                    >
                      <Trans>Import…</Trans>
                    </Button>
                  </>
                )}
              </form.Field>
            </form>
          )}
          {(save.error ?? saved.error) && (
            <p role="alert" className="text-danger text-xs">
              {(save.error ?? saved.error)?.message}
            </p>
          )}
        </div>
      )}
    </SettingRow>
  );
}
