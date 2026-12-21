import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { commands as dictation } from "@anlg/plugin-dictation";
import { Button } from "@anlg/ui/components/ui/button";

import type { SttModelEntry } from "./catalog";
import { displayModelLabel } from "./shared";
import {
  MIN_SAMPLE_MS,
  type SpeedTestResult,
  suggestFromSpeedTest,
  transcriptionSpeed,
} from "./speed-test";

import { liveQueryClient } from "~/db";
import { DetailSection } from "~/settings/ai/shared/provider-detail";
import { prepareTranscriptionTarget } from "~/stt/transcription-targets";
import { useRunBatch } from "~/stt/useRunBatch";

type Sample = { audio_path: string; duration_ms: number };

async function latestSample() {
  const [sample] = await liveQueryClient.execute<Sample>(
    `SELECT audio_path, duration_ms FROM dictation_history
     WHERE audio_path IS NOT NULL AND audio_path <> '' AND duration_ms >= ?
     ORDER BY created_at DESC LIMIT 1`,
    [MIN_SAMPLE_MS],
  );
  return sample ?? null;
}

/**
 * Times each downloaded on-device model on the latest kept dictation and
 * suggests one: the best for the languages that keeps up live, else the
 * fastest, to transcribe after recording. Shown while the experimental
 * speed test is on; switching stays the person's choice.
 */
export function SpeedTestSection({
  provider,
  models,
  current,
  onSelect,
}: {
  provider: string;
  models: readonly SttModelEntry[];
  current: string | undefined;
  onSelect: (provider: string, model: string) => void;
}) {
  const { t } = useLingui();
  const sessionId = useRef(`stt-speed-test-${crypto.randomUUID()}`).current;
  const runBatch = useRunBatch(sessionId);
  const [running, setRunning] = useState<string | null>(null);
  const downloaded = models.filter((model) => model.isDownloaded);

  const test = useMutation({
    mutationFn: async () => {
      const sample = await latestSample();
      if (!sample) {
        throw new Error(
          t`Dictate something for a few seconds first: the test times the models on your latest dictation.`,
        );
      }
      const path = await dictation.historyAudioPath(sample.audio_path);
      if (path.status === "error") {
        throw new Error(t`The audio of your latest dictation is gone.`);
      }

      const results: SpeedTestResult[] = [];
      for (const model of downloaded) {
        setRunning(model.id);
        const target = await prepareTranscriptionTarget({
          provider,
          model: model.id,
          baseUrl: "",
        });
        const run = () =>
          runBatch(path.data, {
            provider,
            model: model.id,
            baseUrl: target.baseUrl,
            apiKey: "",
            deferAudioFinalization: true,
            notifyOnCompletion: false,
            numSpeakers: 1,
            handlePersist: () => {},
          });
        try {
          // The first run loads the model, which a meeting pays only once.
          await run();
          const started = performance.now();
          await run();
          results.push({
            model: model.id,
            speed: transcriptionSpeed(
              sample.duration_ms,
              performance.now() - started,
            ),
          });
        } catch {
          results.push({ model: model.id, speed: 0 });
        } finally {
          await target.restore();
        }
      }
      return results;
    },
    onSettled: () => setRunning(null),
  });

  const order = models.map((model) => model.id);
  const suggestion = test.data ? suggestFromSpeedTest(test.data, order) : null;
  const label = (id: string) =>
    displayModelLabel(id, models.find((model) => model.id === id)?.displayName);

  return (
    <DetailSection title={<Trans>Speed test</Trans>}>
      <div className="flex flex-col gap-2 text-xs">
        <p className="text-muted-foreground">
          <Trans>
            Transcribes your latest dictation with each downloaded model and
            measures how fast this computer runs it.
          </Trans>
        </p>
        <Button
          type="button"
          variant="outline"
          className="h-8 self-start"
          disabled={test.isPending || downloaded.length === 0}
          onClick={() => test.mutate()}
        >
          {running ? (
            <Trans>Testing {label(running)}…</Trans>
          ) : (
            <Trans>Run the speed test</Trans>
          )}
        </Button>
        {test.error ? (
          <p className="text-destructive">{test.error.message}</p>
        ) : null}
        {test.data ? (
          <ul className="flex flex-col gap-1">
            {test.data.map((result) => (
              <li key={result.model} className="flex justify-between gap-4">
                <span>{label(result.model)}</span>
                <span className="text-muted-foreground tabular-nums">
                  {result.speed > 0 ? (
                    <Trans>{result.speed.toFixed(1)}× real time</Trans>
                  ) : (
                    <Trans>Failed</Trans>
                  )}
                </span>
              </li>
            ))}
          </ul>
        ) : null}
        {suggestion ? (
          <div className="flex items-center justify-between gap-4">
            <p>
              {suggestion.live ? (
                <Trans>
                  {label(suggestion.model)} keeps up with live transcription
                  here.
                </Trans>
              ) : (
                <Trans>
                  No model keeps up live here. {label(suggestion.model)} is the
                  fastest: use it to transcribe after the recording.
                </Trans>
              )}
            </p>
            {suggestion.model === current ? null : (
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => onSelect(provider, suggestion.model)}
              >
                <Trans>Use it</Trans>
              </Button>
            )}
          </div>
        ) : null}
      </div>
    </DetailSection>
  );
}
