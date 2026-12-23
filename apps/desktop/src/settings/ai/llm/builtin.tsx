import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import {
  commands,
  events,
  type LlmModel,
  type LlmModelEntry,
  type ServerState,
} from "@anlg/plugin-local-llm";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import {
  CircleNotch,
  DownloadSimple,
  FolderOpen,
  Trash,
  WarningCircle,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { BUILTIN_PROVIDER_ID, startBuiltinDownload } from "./builtin-downloads";

import { asLlmError, builtinErrorMessage } from "~/ai/builtin-fetch";
import { isCleanupOnlyModel } from "~/ai/cleanup-only-model";
import { useNotifications } from "~/contexts/notifications";
import { Chip } from "~/settings/ai/shared/chip";
import { builtinQueries } from "~/settings/ai/shared/list-builtin";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import {
  ModelOption,
  ModelOptionList,
} from "~/settings/ai/shared/model-options";
import { DetailSection } from "~/settings/ai/shared/provider-detail";
import { DownloadProgressBar, LicenseNote } from "~/settings/ai/stt/model-rows";
import {
  formatDownloadProgress,
  formatModelSize,
} from "~/settings/ai/stt/shared";
import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { usePendingLlmSelection } from "~/store/zustand/pending-llm-selection";

const DESCRIPTIONS: Record<LlmModel, MessageDescriptor> = {
  "qwen3-4b": msg`Qwen's 4-billion-parameter model: good summaries at a size most Macs can run.`,
  "qwen3-8b": msg`Qwen's 8-billion-parameter model: better summaries, for Macs with 16 GB of memory or more.`,
  "granite-4.0-micro": msg`IBM's 3-billion-parameter model, which fits longer meetings into less memory.`,
  "ministral-3-8b": msg`Mistral AI's 8-billion-parameter multilingual model.`,
  "ministral-3-3b": msg`Mistral AI's 3-billion-parameter multilingual model, for Macs with less memory.`,
  "openwhispr-text-edit-0.8b": msg`OpenWhispr's smallest and fastest cleanup model.`,
  "openwhispr-text-edit-2b": msg`OpenWhispr's balanced cleanup model, the one to start with.`,
  "openwhispr-text-edit-4b": msg`OpenWhispr's most accurate cleanup model, slower than the others.`,
};

// Linux on x86-64 runs the same models, on any GPU Vulkan reaches or else
// on the CPU.
const COMPUTER_DESCRIPTIONS: Partial<Record<LlmModel, MessageDescriptor>> = {
  "qwen3-4b": msg`Qwen's 4-billion-parameter model: good summaries at a size most computers can run.`,
  "qwen3-8b": msg`Qwen's 8-billion-parameter model: better summaries, for computers with 16 GB of memory or more.`,
  "ministral-3-3b": msg`Mistral AI's 3-billion-parameter multilingual model, for computers with less memory.`,
};

// About 150 spoken words a minute, plus room for the instructions and the
// summary itself.
function meetingMinutes(context: number) {
  return Math.max(0, Math.floor((context - 2048) / 200 / 5) * 5);
}

export function BuiltinModels({
  checkedModel,
  onSelect,
}: {
  checkedModel: string | undefined;
  onSelect: (model: string) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const runtime = useQuery(builtinQueries.runtime());
  const models = useQuery({
    ...builtinQueries.models(),
    enabled: runtime.data?.available === true,
  });

  useMountEffect(() => {
    const unlisten = events.llmServerStateChanged.listen((event) => {
      queryClient.setQueryData(
        builtinQueries.server().queryKey,
        event.payload.state,
      );
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  });

  const mac = platform() === "macos";
  const windows = platform() === "windows";

  if (runtime.data && !runtime.data.available) {
    return (
      <DetailSection title={<Trans>Models</Trans>}>
        <p className="text-muted-foreground text-xs">
          {runtime.data.reason === "missing_binary" && windows ? (
            <Trans>
              This build of Librelog doesn’t include the model server. Run
              “cargo xtask prepare-llama-server” before building Librelog to add
              it.
            </Trans>
          ) : runtime.data.reason === "missing_binary" && !mac ? (
            <Trans>
              This build of Librelog doesn’t include the model server. The
              release for Linux on x86-64 does.
            </Trans>
          ) : runtime.data.reason === "missing_binary" ? (
            <Trans>
              This build of Librelog doesn’t include the model server. The
              release for Macs with Apple silicon does.
            </Trans>
          ) : (
            <Trans>
              Built-in models run in Librelog for Macs with Apple silicon,
              downloaded from its website. This version can’t run them.
            </Trans>
          )}
        </p>
      </DetailSection>
    );
  }

  const entries = models.data ?? [];

  return (
    <>
      <BuiltinServerStatus entries={entries} />
      <SpeculativeDecoding />
      <DetailSection
        title={<Trans>Models</Trans>}
        actions={<ShowModelsFolder />}
      >
        {models.isPending ? (
          <p
            role="status"
            className="text-muted-foreground flex items-center gap-1.5 text-xs"
          >
            <CircleNotch className="size-3 animate-spin" aria-hidden />
            <Trans>Loading models…</Trans>
          </p>
        ) : models.error ? (
          <p role="alert" className="text-danger text-xs">
            {models.error.message}
          </p>
        ) : (
          <BuiltinModelList
            label={t`Built-in models`}
            entries={entries.filter(({ id }) => !isCleanupOnlyModel(id))}
            checkedModel={checkedModel}
            onSelect={onSelect}
          />
        )}
      </DetailSection>
      <CleanupModels
        entries={entries.filter(({ id }) => isCleanupOnlyModel(id))}
      />
    </>
  );
}

// OpenWhispr's Text Edit models follow no other instruction, so they never
// become the Intelligence model, only the one that cleans up dictation.
function CleanupModels({ entries }: { entries: LlmModelEntry[] }) {
  const { t } = useLingui();
  const provider = useConfigValue("dictation_cleanup_provider");
  const model = useConfigValue("dictation_cleanup_model");
  const setValues = useSetSettingValues();
  if (entries.length === 0) return null;

  return (
    <DetailSection title={<Trans>Dictation cleanup only</Trans>}>
      <p className="text-muted-foreground mb-2 text-xs">
        <Trans>
          Small models trained to fix punctuation, fillers and self-corrections
          in dictation. They don’t write summaries or chat, and they don’t read
          your cleanup instructions. Choosing one changes only the cleanup model
          in Dictation settings.
        </Trans>
      </p>
      <BuiltinModelList
        label={t`Dictation cleanup models`}
        entries={entries}
        checkedModel={provider === BUILTIN_PROVIDER_ID ? model : undefined}
        onSelect={(id) =>
          setValues({
            dictation_cleanup_provider: BUILTIN_PROVIDER_ID,
            dictation_cleanup_model: id,
          })
        }
      />
    </DetailSection>
  );
}

function BuiltinModelList({
  label,
  entries,
  checkedModel,
  onSelect,
}: {
  label: string;
  entries: LlmModelEntry[];
  checkedModel: string | undefined;
  onSelect: (model: string) => void;
}) {
  const { i18n } = useLingui();
  const mac = platform() === "macos";
  const tabbableModel =
    entries.find(({ id }) => id === checkedModel)?.id ??
    entries.find(({ downloaded }) => downloaded)?.id;

  return (
    <ModelOptionList label={label}>
      {entries.map((entry) => {
        const name = displayLlmModelId(entry.id);
        const { fit, context } = entry.admission;
        return (
          <ModelOption
            key={entry.id}
            name={name}
            checked={entry.id === checkedModel}
            disabled={!entry.downloaded || fit === "tooLarge"}
            tabbable={entry.id === tabbableModel}
            onSelect={() => onSelect(entry.id)}
            chips={
              <>
                {entry.best ? (
                  <Chip emphasis>
                    {mac ? (
                      <Trans>Best for this Mac</Trans>
                    ) : (
                      <Trans>Best for this computer</Trans>
                    )}
                  </Chip>
                ) : null}
                <FitChip fit={fit} mac={mac} />
              </>
            }
            description={i18n._(
              (!mac && COMPUTER_DESCRIPTIONS[entry.id]) ||
                DESCRIPTIONS[entry.id],
            )}
            details={
              context && isCleanupOnlyModel(entry.id) ? null : context ? (
                <span className="text-muted-foreground text-xs">
                  {mac ? (
                    <Trans>
                      Reads about {meetingMinutes(context)} minutes of meeting
                      at once on this Mac
                    </Trans>
                  ) : (
                    <Trans>
                      Reads about {meetingMinutes(context)} minutes of meeting
                      at once on this computer
                    </Trans>
                  )}
                </span>
              ) : (
                <span className="text-muted-foreground text-xs">
                  <Trans>
                    Needs about {formatModelSize(entry.admission.estimateBytes)}{" "}
                    of memory.
                  </Trans>
                </span>
              )
            }
            aside={<BuiltinModelActions entry={entry} name={name} />}
            footer={
              <LicenseNote
                license={entry.license}
                sourceUrl={entry.sourceUrl}
              />
            }
          />
        );
      })}
    </ModelOptionList>
  );
}

function FitChip({
  fit,
  mac,
}: {
  fit: LlmModelEntry["admission"]["fit"];
  mac: boolean;
}) {
  const { t } = useLingui();
  switch (fit) {
    case "fits":
      return (
        <Chip
          title={
            mac
              ? t`Uses at most half of this Mac’s memory.`
              : t`Uses at most half of this computer’s memory.`
          }
        >
          <Trans>Fits</Trans>
        </Chip>
      );
    case "tight":
      return (
        <Chip
          title={t`Runs with a short context and leaves little memory for other apps.`}
        >
          <Trans>Tight</Trans>
        </Chip>
      );
    case "tooLarge":
      return (
        <Chip>
          {mac ? (
            <Trans>Too large for this Mac</Trans>
          ) : (
            <Trans>Too large for this computer</Trans>
          )}
        </Chip>
      );
  }
}

function BuiltinServerStatus({ entries }: { entries: LlmModelEntry[] }) {
  const queryClient = useQueryClient();
  const server = useQuery(builtinQueries.server());
  const stop = useMutation({
    mutationFn: () => commands.stopServer(),
    onSuccess: () =>
      queryClient.invalidateQueries({
        queryKey: builtinQueries.server().queryKey,
      }),
  });
  const state: ServerState = server.data ?? { status: "stopped" };
  const name =
    "model" in state
      ? (entries.find(({ id }) => id === state.model)?.displayName ??
        displayLlmModelId(state.model))
      : "";

  return (
    <DetailSection title={<Trans>Model server</Trans>}>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="text-muted-foreground min-w-0 flex-1">
          {state.status === "stopped" ? (
            <Trans>
              Not running. It starts with the first summary or chat and stops
              after 5 idle minutes to free memory.
            </Trans>
          ) : state.status === "starting" ? (
            <Trans>Loading {name}…</Trans>
          ) : state.status === "ready" ? (
            <Trans>
              {name} is running with {Math.round(state.context / 1024)}K tokens
              of context.
            </Trans>
          ) : (
            <span role="alert" className="text-danger flex items-start gap-1.5">
              <WarningCircle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
              <span className="min-w-0 break-words">
                {state.gaveUp ? (
                  <Trans>
                    {name} failed to start three times: {state.message}
                  </Trans>
                ) : (
                  state.message
                )}
              </span>
            </span>
          )}
        </span>
        {state.status === "ready" || state.status === "failed" ? (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={stop.isPending}
            onClick={() => stop.mutate()}
          >
            {state.status === "ready" ? (
              <Trans>Stop</Trans>
            ) : (
              <Trans>Try again</Trans>
            )}
          </Button>
        ) : null}
      </div>
    </DetailSection>
  );
}

// Experimental, so off by default: its speed-up varies by model and
// computer. The server restarts with the new value on its next request.
function SpeculativeDecoding() {
  const enabled = useConfigValue("local_llm_speculative");
  const setEnabled = useSetSettingValue("local_llm_speculative");

  return (
    <DetailSection title={<Trans>Experimental</Trans>}>
      <SettingSwitchRow
        title={<Trans>Faster answers with speculative decoding</Trans>}
        description={
          <Trans>
            Guesses the next words from the meeting or dictation the model is
            reading and checks them in one step. Cleanup and summaries that
            repeat their source get faster; the text is the same. The model
            reloads with the next summary or chat.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
    </DetailSection>
  );
}

function ShowModelsFolder() {
  const open = useMutation({
    mutationFn: async () => {
      const result = await commands.modelsDir();
      if (result.status === "error") {
        throw new Error(builtinErrorMessage(asLlmError(result.error)));
      }
      await openerCommands.openPath(result.data, null);
    },
  });

  return (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      onClick={() => open.mutate()}
    >
      <FolderOpen className="size-3.5" aria-hidden />
      {platform() === "macos" ? (
        <Trans>Show in Finder</Trans>
      ) : (
        <Trans>Show in folder</Trans>
      )}
    </Button>
  );
}

function BuiltinModelActions({
  entry,
  name,
}: {
  entry: LlmModelEntry;
  name: string;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { activeDownloads } = useNotifications();
  const pending = usePendingLlmSelection((state) => state.model);
  const failure = usePendingLlmSelection(
    (state) => state.failedDownloads[entry.id],
  );
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const download = activeDownloads.find(({ model }) => model === entry.id);
  const sizeLabel = formatModelSize(entry.sizeBytes);

  const start = useMutation({
    mutationFn: () => startBuiltinDownload(entry.id),
    onSettled: () =>
      queryClient.invalidateQueries({
        queryKey: builtinQueries.models().queryKey,
      }),
  });
  const cancel = useMutation({
    mutationFn: async () => {
      const result = await commands.cancelDownload(entry.id);
      if (result.status === "error") {
        throw new Error(builtinErrorMessage(asLlmError(result.error)));
      }
    },
    onSettled: () =>
      queryClient.invalidateQueries({
        queryKey: builtinQueries.models().queryKey,
      }),
  });
  const remove = useMutation({
    mutationFn: async () => {
      const result = await commands.deleteModel(entry.id);
      if (result.status === "error") {
        throw new Error(builtinErrorMessage(asLlmError(result.error)));
      }
    },
    onSuccess: async () => {
      setConfirmingDelete(false);
      await queryClient.invalidateQueries({ queryKey: ["builtin-llm"] });
      await queryClient.invalidateQueries({ queryKey: ["models", "builtin"] });
    },
  });
  const error = start.error ?? cancel.error ?? remove.error;

  if (download || entry.downloading || start.isPending) {
    const progress = download && !download.isStarting ? download.progress : 0;
    const progressLabel = formatDownloadProgress(progress);
    return (
      <>
        <span className="text-faint font-mono text-xs">
          {progressLabel ? (
            <Trans>Downloading · {progressLabel}</Trans>
          ) : (
            <Trans>Starting download…</Trans>
          )}
        </span>
        <DownloadProgressBar
          label={t`Downloading ${name}`}
          progress={progress}
          className="w-40"
        />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={cancel.isPending}
          onClick={() => cancel.mutate()}
        >
          <Trans>Cancel download</Trans>
        </Button>
        {pending === entry.id ? (
          <span className="text-muted-foreground max-w-48 text-right text-xs">
            <Trans>
              Librelog switches to this model when the download finishes.
            </Trans>
          </span>
        ) : null}
        {error ? <ActionError message={error.message} /> : null}
      </>
    );
  }

  if (!entry.downloaded) {
    return (
      <>
        {sizeLabel ? (
          <span className="text-faint font-mono text-xs">{sizeLabel}</span>
        ) : null}
        <Button
          type="button"
          variant="outline"
          size="sm"
          aria-label={t`Download ${name}`}
          disabled={entry.admission.fit === "tooLarge"}
          onClick={() => start.mutate()}
        >
          <DownloadSimple className="size-3.5" aria-hidden />
          {failure ? <Trans>Resume download</Trans> : <Trans>Download</Trans>}
        </Button>
        {error || failure ? (
          <ActionError message={error?.message ?? failure ?? ""} />
        ) : null}
      </>
    );
  }

  return (
    <>
      <span className="text-faint font-mono text-xs">
        {sizeLabel ? (
          <Trans>{sizeLabel} · downloaded</Trans>
        ) : (
          <Trans>Downloaded</Trans>
        )}
      </span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-label={t`Delete ${name}`}
        onClick={() => setConfirmingDelete(true)}
      >
        {remove.isPending ? (
          <CircleNotch className="size-3.5 animate-spin" aria-hidden />
        ) : (
          <Trash className="size-3.5" aria-hidden />
        )}
        <Trans>Delete</Trans>
      </Button>
      {error ? <ActionError message={error.message} /> : null}
      <DestructiveConfirmationDialog
        open={confirmingDelete}
        onOpenChange={setConfirmingDelete}
        title={<Trans>Delete {name}?</Trans>}
        description={
          <Trans>
            The model file is removed from this computer. You can download it
            again later.
          </Trans>
        }
        confirmLabel={<Trans>Delete model</Trans>}
        isPending={remove.isPending}
        confirmVariant="default"
        onConfirm={() => remove.mutate()}
      />
    </>
  );
}

function ActionError({ message }: { message: string }) {
  return (
    <span role="alert" className="text-danger max-w-48 text-right text-xs">
      {message}
    </span>
  );
}
