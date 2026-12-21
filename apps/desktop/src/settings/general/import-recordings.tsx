import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { downloadDir } from "@tauri-apps/api/path";
import { open as selectFiles } from "@tauri-apps/plugin-dialog";

import { importRecordingLink, importRecordings } from "@anlg/plugin-db";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";

import { useFolderPaths } from "~/session/queries/folders";
import { SettingRow } from "~/settings/setting-row";
import { AUDIO_EXTENSIONS } from "~/stt/useUploadFile";

/**
 * Imports any number of recordings, or one from a link, each as its own
 * meeting. They join the recording import queue, which transcribes and
 * summarizes them one at a time in the background.
 */
export function ImportRecordingsSettings() {
  const { t } = useLingui();
  const folders = useFolderPaths();
  const form = useForm({
    defaultValues: { folder: "", link: "" },
    onSubmit: ({ value, formApi }) =>
      importLink.mutate(value, {
        onSuccess: () => formApi.setFieldValue("link", ""),
      }),
  });

  const importFiles = useMutation({
    mutationFn: async (folder: string) => {
      const selected = await selectFiles({
        title: t`Import recordings`,
        multiple: true,
        directory: false,
        defaultPath: await downloadDir(),
        filters: [{ name: t`Audio and video`, extensions: AUDIO_EXTENSIONS }],
      });
      const filePaths = Array.isArray(selected)
        ? selected
        : selected
          ? [selected]
          : [];
      if (filePaths.length === 0) return null;
      return importRecordings({ filePaths, folderPath: folder || null });
    },
    onSuccess: (results) => {
      if (!results) return;
      const failed = results.filter((result) => result.error);
      const queued = results.length - failed.length;
      if (queued > 0) {
        toast.success(
          queued === 1
            ? t`1 recording queued. It becomes a note once it's transcribed.`
            : t`${queued} recordings queued. Each becomes a note once it's transcribed.`,
        );
      }
      for (const result of failed) {
        const name = result.source.split(/[\\/]/).pop() ?? result.source;
        toast.error(t`Could not import ${name}: ${result.error ?? ""}`);
      }
    },
    onError: (error) => toast.error(String(error)),
  });

  const importLink = useMutation({
    mutationFn: ({ folder, link }: { folder: string; link: string }) =>
      importRecordingLink({ url: link.trim(), folderPath: folder || null }),
    onSuccess: () =>
      toast.success(
        t`Recording downloaded and queued. It becomes a note once it's transcribed.`,
      ),
  });

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        id="import-recordings"
        title={<Trans>Import recordings</Trans>}
        description={
          <Trans>
            Choose as many audio or video files as you like. Each one becomes
            its own note, transcribed and summarized in turn in the background.
          </Trans>
        }
      >
        {() => (
          <form.Subscribe selector={(state) => state.values.folder}>
            {(folder) => (
              <Button
                type="button"
                variant="outline"
                className="h-9 w-full justify-center"
                disabled={importFiles.isPending}
                onClick={() => importFiles.mutate(folder)}
              >
                <Trans>Choose files…</Trans>
              </Button>
            )}
          </form.Subscribe>
        )}
      </SettingRow>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          event.stopPropagation();
          void form.handleSubmit();
        }}
      >
        <SettingRow
          title={<Trans>Import from a link</Trans>}
          description={
            <Trans>
              A link to an audio or video file is downloaded. YouTube, Vimeo and
              Loom links need yt-dlp installed on this computer.
            </Trans>
          }
        >
          {(labelProps) => (
            <form.Field name="link">
              {(field) => (
                <div className="flex w-full gap-2">
                  <Input
                    {...labelProps}
                    type="url"
                    className="h-7"
                    placeholder="https://"
                    value={field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                  />
                  <Button
                    type="submit"
                    size="sm"
                    className="h-7"
                    disabled={
                      importLink.isPending || field.state.value.trim() === ""
                    }
                  >
                    {importLink.isPending ? (
                      <Trans>Downloading…</Trans>
                    ) : (
                      <Trans>Import</Trans>
                    )}
                  </Button>
                </div>
              )}
            </form.Field>
          )}
        </SettingRow>
        <SettingRow
          title={<Trans>File imports in</Trans>}
          description={<Trans>The folder the imported notes go to.</Trans>}
        >
          {(labelProps) => (
            <form.Field name="folder">
              {(field) => (
                <select
                  {...labelProps}
                  className="border-input bg-background h-7 w-full rounded-md border px-2 text-xs"
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                >
                  <option value="">{t`No folder`}</option>
                  {folders.map((folder) => (
                    <option key={folder} value={folder}>
                      {folder}
                    </option>
                  ))}
                </select>
              )}
            </form.Field>
          )}
        </SettingRow>
        {importLink.error && (
          <p role="alert" className="text-danger px-2 text-xs">
            {importLink.error instanceof Error
              ? importLink.error.message
              : String(importLink.error)}
          </p>
        )}
      </form>
    </div>
  );
}
