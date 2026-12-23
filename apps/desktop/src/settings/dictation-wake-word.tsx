import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { commands as localStt } from "@anlg/plugin-local-stt";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { formatModelSize } from "./ai/stt/shared";
import { TextSetting } from "./dictation-phrases";

import { voicePromptPhraseProblem } from "~/dictation/refine";
import {
  useWakeWordState,
  WAKE_WORD_MODELS,
  wakeWordModel,
  type WakeWordModel,
} from "~/dictation/wake-word";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { localSttQueries } from "~/stt/useLocalSttModel";

/** Starting and ending a dictation by voice, with the microphone listening. */
export function DictationWakeWordSettings() {
  const { t } = useLingui();
  const enabled = useConfigValue("dictation_wake_word");
  const setEnabled = useSetSettingValue("dictation_wake_word");
  const model = wakeWordModel(useConfigValue("dictation_wake_model"));
  const setModel = useSetSettingValue("dictation_wake_model");
  const supported = useQuery(localSttQueries.supportedModels());
  const models = WAKE_WORD_MODELS.flatMap(
    (id) => supported.data?.find((entry) => entry.key === id) ?? [],
  );
  // Without a local engine for this computer there is nothing to listen with.
  if (supported.isSuccess && models.length === 0) return null;

  return (
    <>
      <SettingSwitchRow
        id="wake-word"
        title={<Trans>Wake word</Trans>}
        description={
          <Trans>
            Say a phrase to start dictating and another to finish, with no keys.
            While this is on, the microphone stays open and a small model on
            this computer listens for the phrases; nothing it hears is saved or
            sent. It pauses during meetings and while the screen is locked.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && (
        <>
          <WakeWordStatus model={model} />
          <TextSetting
            setting="dictation_wake_phrase"
            label={<Trans>Phrase that starts dictation</Trans>}
            hint={
              <Trans>
                Leave it empty to use "start dictation" and, in Portuguese,
                "começar ditado" or "iniciar ditado". Say it on its own, then
                wait for the start sound.
              </Trans>
            }
            placeholder={t`start dictation`}
            problem={voicePromptPhraseProblem}
          />
          <TextSetting
            setting="dictation_stop_phrase_text"
            label={<Trans>Phrase that ends dictation</Trans>}
            hint={
              <Trans>
                Leave it empty to use "stop dictation" and, in Portuguese,
                "parar ditado" or "pare o ditado". Say it at the end; it isn't
                typed.
              </Trans>
            }
            placeholder={t`stop dictation`}
            problem={voicePromptPhraseProblem}
          />
          <SettingRow
            title={<Trans>Listening model</Trans>}
            description={
              <Trans>
                Runs on the processor, and only when it hears something as short
                as a phrase. Tiny is lighter; Base makes fewer mistakes. The
                English ones suit English phrases best.
              </Trans>
            }
          >
            {(labelProps) => (
              <Select value={model} onValueChange={setModel}>
                <SelectTrigger
                  {...labelProps}
                  className={SETTING_CONTROL_CLASS}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {models.map((entry) => (
                    <SelectItem key={entry.key} value={String(entry.key)}>
                      {entry.display_name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </SettingRow>
        </>
      )}
    </>
  );
}

function WakeWordStatus({ model }: { model: WakeWordModel }) {
  const state = useWakeWordState((current) => current.state);
  if (state.type === "noModel")
    return <DownloadModel key={model} model={model} />;
  return (
    <p role="status" className="text-muted-foreground -mt-4 text-xs">
      {state.type === "listening" ? (
        <Trans>Listening for your phrase now.</Trans>
      ) : state.type === "starting" ? (
        <Trans>Starting to listen…</Trans>
      ) : state.type === "failed" ? (
        <span className="text-destructive">
          <Trans>Can't listen: {localizeExternalMessage(state.message)}</Trans>
        </span>
      ) : state.type === "paused" ? (
        state.reason === "meeting" ? (
          <Trans>Paused while a meeting records.</Trans>
        ) : state.reason === "voiceChat" ? (
          <Trans>Paused while you talk with the chat.</Trans>
        ) : state.reason === "locked" ? (
          <Trans>Paused while the screen is locked.</Trans>
        ) : (
          <Trans>Paused with your shortcuts.</Trans>
        )
      ) : (
        <Trans>Not listening while dictation is off.</Trans>
      )}
    </p>
  );
}

function DownloadModel({ model }: { model: WakeWordModel }) {
  const queryClient = useQueryClient();
  const supported = useQuery(localSttQueries.supportedModels());
  const entry = supported.data?.find((candidate) => candidate.key === model);
  const downloading = useQuery({
    ...localSttQueries.isDownloading(model),
    refetchInterval: (query) => {
      const running =
        query.state.data?.status === "ok" && query.state.data.data;
      if (!running) return false;
      void queryClient.invalidateQueries({
        queryKey: localSttQueries.isDownloaded(model).queryKey,
      });
      return 1_000;
    },
  });
  const download = useMutation({
    mutationFn: async () => {
      const result = await localStt.downloadModel(model);
      if (result.status === "error") throw new Error(result.error);
    },
    onSettled: () =>
      queryClient.invalidateQueries({
        queryKey: localSttQueries.isDownloading(model).queryKey,
      }),
  });
  const busy = download.isPending || downloading.data === true;
  const size = formatModelSize(entry?.size_bytes);
  return (
    <div className="-mt-4 flex flex-wrap items-center gap-3 text-xs">
      <span className="text-muted-foreground">
        <Trans>Not listening yet: its model has to be downloaded.</Trans>
      </span>
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={busy}
        onClick={() => download.mutate()}
      >
        {busy ? (
          <Trans>Downloading…</Trans>
        ) : size ? (
          <Trans>Download ({size})</Trans>
        ) : (
          <Trans>Download</Trans>
        )}
      </Button>
      {download.error && (
        <span role="alert" className="text-destructive">
          {localizeExternalMessage(download.error.message)}
        </span>
      )}
    </div>
  );
}
