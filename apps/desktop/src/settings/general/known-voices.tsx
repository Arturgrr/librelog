import { Plural, Trans, useLingui } from "@lingui/react/macro";
import {
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useState } from "react";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import { MinusCircle } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { useLocalUserId } from "~/shared/owner-user";

const KNOWN_VOICES_KEY = ["known-voices"];

export const KNOWN_VOICES_QUERY = queryOptions({
  queryKey: KNOWN_VOICES_KEY,
  queryFn: async () => {
    const result = await transcriptionCommands.listKnownVoices();
    if (result.status === "error") throw new Error(result.error);
    return result.data;
  },
});

/** The people whose voices meetings recognize, each forgotten with one click. */
export function KnownVoices() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const localUserId = useLocalUserId();
  const [confirmingAll, setConfirmingAll] = useState(false);
  const voices = useQuery(KNOWN_VOICES_QUERY);
  const forget = useMutation({
    mutationFn: async (humanId: string | null) => {
      const result = await transcriptionCommands.forgetKnownVoices(humanId);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    onSettled: () => {
      setConfirmingAll(false);
      return queryClient.invalidateQueries({ queryKey: KNOWN_VOICES_KEY });
    },
  });

  const people = voices.data?.people ?? [];
  const unnamed = voices.data?.unnamedSamples ?? 0;
  if (!voices.data || (people.length === 0 && unnamed === 0)) return null;

  return (
    <section className="mt-6 flex flex-col gap-3">
      <div>
        <h3 className="text-sm font-medium">
          <Trans>Known voices</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Meetings recognize these people by their voiceprints. Forget one to
            delete it from this device; names already in transcripts stay.
          </Trans>
        </p>
      </div>
      {people.length > 0 && (
        <div className="bg-card shadow-raised divide-border-muted divide-y overflow-hidden rounded-lg">
          {people.map((person) => {
            const name =
              person.name.trim() ||
              (person.humanId === localUserId ? t`You` : t`Unnamed contact`);
            const meetings = person.meetings;
            return (
              <div
                key={person.humanId}
                className="flex min-h-12 items-center justify-between gap-3 py-3 pr-3 pl-4"
              >
                <span className="flex min-w-0 flex-col text-sm">
                  <span className="truncate">{name}</span>
                  <span className="text-muted-foreground text-xs">
                    <Plural
                      value={meetings}
                      one="Learned from # meeting"
                      other="Learned from # meetings"
                    />
                  </span>
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={forget.isPending}
                  onClick={() => forget.mutate(person.humanId)}
                  aria-label={t`Forget the voice of ${name}`}
                >
                  <MinusCircle className="size-3.5" aria-hidden="true" />
                  <Trans>Forget</Trans>
                </Button>
              </div>
            );
          })}
        </div>
      )}
      {unnamed > 0 && (
        <p className="text-muted-foreground text-xs">
          <Plural
            value={unnamed}
            one="# voice sample waits for its speaker to be named. Unnamed samples are deleted after 45 days."
            other="# voice samples wait for their speakers to be named. Unnamed samples are deleted after 45 days."
          />
        </p>
      )}
      <div className="flex items-center gap-2">
        {confirmingAll ? (
          <>
            <Button
              type="button"
              variant="destructive"
              size="sm"
              disabled={forget.isPending}
              onClick={() => forget.mutate(null)}
            >
              <Trans>Forget all voices</Trans>
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => setConfirmingAll(false)}
            >
              <Trans>Cancel</Trans>
            </Button>
          </>
        ) : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setConfirmingAll(true)}
          >
            <Trans>Forget all voices…</Trans>
          </Button>
        )}
      </div>
      {confirmingAll && (
        <p className="text-muted-foreground text-xs">
          <Trans>
            This deletes every voiceprint and unnamed voice sample on this
            device. Turn off Remember speakers to stop learning new ones.
          </Trans>
        </p>
      )}
      {forget.isError && (
        <p role="alert" className="text-destructive text-xs">
          <Trans>The voices could not be forgotten. Try again.</Trans>
        </p>
      )}
    </section>
  );
}
