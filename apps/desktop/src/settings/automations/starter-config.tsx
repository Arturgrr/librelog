import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { open as selectFolder } from "@tauri-apps/plugin-dialog";
import { type ReactNode } from "react";

import type { MarkdownExportOptions } from "@anlg/plugin-local-api";
import { FolderOpen } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { MarkdownExportOptionsConfig } from "./markdown-export-options";

import {
  type AutomationRunRecord,
  parseAutomationRunRecord,
} from "~/automations/engine";
import {
  DEFAULT_MARKDOWN_EXPORT_OPTIONS,
  hasMarkdownExportContent,
  parseMarkdownExportOptions,
} from "~/automations/markdown-export";
import { formatRelativeToNow } from "~/i18n/format";
import { setSettingValue, useStoredSettingValue } from "~/settings/queries";
import { type SettingKey } from "~/settings/schema";

export function AutomationLastRunLine({
  settingKey,
  lastRun: lastRunOverride,
}: {
  settingKey?: SettingKey;
  lastRun?: AutomationRunRecord | null;
}) {
  const { i18n } = useLingui();
  const storedLastRun = parseAutomationRunRecord(
    useStoredSettingValue(settingKey ?? "automation_draft_template").value as
      | string
      | undefined,
  );
  const lastRun =
    lastRunOverride !== undefined ? lastRunOverride : storedLastRun;
  if (!lastRun) {
    return null;
  }
  const relative = formatRelativeToNow(new Date(lastRun.at), i18n.locale);
  return (
    <p
      className={cn([
        "mt-3 truncate text-xs",
        lastRun.status === "error"
          ? "text-destructive"
          : "text-muted-foreground",
      ])}
      title={lastRun.detail}
    >
      {lastRun.status === "success" ? (
        <Trans>
          Last run {relative}: {lastRun.detail}
        </Trans>
      ) : (
        <Trans>
          Last run failed {relative}: {lastRun.detail}
        </Trans>
      )}
    </p>
  );
}

function ConfigRow({
  title,
  value,
  children,
}: {
  title: ReactNode;
  value: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="min-w-0">
        <h4 className="text-xs font-semibold">{title}</h4>
        <p className="text-muted-foreground mt-1 truncate text-xs">{value}</p>
      </div>
      {children}
    </div>
  );
}

export function MarkdownExportConfig({
  value,
  onChange,
  settingKey = "automation_markdown_export_directory",
}: {
  value?: string;
  onChange?: (directory: string) => void;
  settingKey?:
    | "automation_markdown_export_directory"
    | "automation_markdown_mirror_directory";
} = {}) {
  const { t } = useLingui();
  const storedDirectory = (
    useStoredSettingValue(settingKey).value ?? ""
  ).trim();
  const directory = (value ?? storedDirectory).trim();
  const chooseFolderMutation = useMutation({
    mutationKey: ["automation-markdown-export-folder", settingKey],
    mutationFn: async () => {
      const selected = await selectFolder({
        title: t`Choose export folder`,
        directory: true,
        multiple: false,
        defaultPath: directory || undefined,
      });
      if (typeof selected === "string" && selected) {
        if (onChange) {
          onChange(selected);
          return;
        }
        await setSettingValue(settingKey, selected);
      }
    },
    onError: () => toast.error(t`Could not update the export folder`),
  });

  return (
    <ConfigRow
      title={<Trans>Export folder</Trans>}
      value={directory || <Trans>No folder selected yet.</Trans>}
    >
      <Button
        type="button"
        size="sm"
        variant="outline"
        onClick={() => chooseFolderMutation.mutate()}
        disabled={chooseFolderMutation.isPending}
      >
        <FolderOpen size={14} />
        <Trans>Choose folder</Trans>
      </Button>
    </ConfigRow>
  );
}

export function MarkdownMirrorFormat() {
  const stored =
    useStoredSettingValue("automation_markdown_mirror_options").value ?? "";
  // Remount when the saved options change so the form starts from them.
  return <MarkdownMirrorFormatForm key={stored} stored={stored} />;
}

function MarkdownMirrorFormatForm({ stored }: { stored: string }) {
  const { t } = useLingui();
  const saveMutation = useMutation({
    mutationKey: ["automation-markdown-mirror-options"],
    mutationFn: (options: MarkdownExportOptions) =>
      setSettingValue(
        "automation_markdown_mirror_options",
        JSON.stringify(options),
      ),
    onSuccess: () => toast.success(t`Format saved`),
    onError: () => toast.error(t`Could not save the format`),
  });
  const form = useForm({
    defaultValues: { options: parseStoredMarkdownOptions(stored) },
    onSubmit: ({ value }) => saveMutation.mutate(value.options),
  });

  return (
    <form
      className="mt-4"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <h4 className="text-xs font-semibold">
        <Trans>Format</Trans>
      </h4>
      <form.Field name="options">
        {(field) => (
          <MarkdownExportOptionsConfig
            options={field.state.value}
            onChange={field.handleChange}
            allowSeparateNotesFile={false}
          />
        )}
      </form.Field>
      <form.Subscribe
        selector={(state) => ({
          dirty: state.isDirty,
          valid: hasMarkdownExportContent(state.values.options),
        })}
      >
        {({ dirty, valid }) => (
          <Button
            type="submit"
            size="sm"
            variant="outline"
            className="mt-3"
            disabled={!dirty || !valid || saveMutation.isPending}
          >
            <Trans>Save format</Trans>
          </Button>
        )}
      </form.Subscribe>
    </form>
  );
}

function parseStoredMarkdownOptions(stored: string): MarkdownExportOptions {
  try {
    return parseMarkdownExportOptions(stored ? JSON.parse(stored) : {});
  } catch {
    return DEFAULT_MARKDOWN_EXPORT_OPTIONS;
  }
}
