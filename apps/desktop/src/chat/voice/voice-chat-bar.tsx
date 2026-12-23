import { Trans, useLingui } from "@lingui/react/macro";

import {
  CircleNotch,
  Microphone,
  SpeakerHigh,
  Square,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import type { VoiceState } from "./conversation";
import { useVoiceChat } from "./state";

/** What the conversation is doing, and how to end it. */
export function VoiceChatBar({
  state,
  onInterrupt,
}: {
  state: VoiceState;
  onInterrupt: () => void;
}) {
  const { t } = useLingui();
  const end = useVoiceChat((voice) => voice.end);
  return (
    <div
      data-voice-chat={state}
      className="flex min-h-8 w-full items-center gap-2"
    >
      <div
        role="status"
        className="text-muted-foreground flex min-w-0 flex-1 items-center gap-2 text-xs"
      >
        <StateIcon state={state} />
        <span className="truncate">
          {state === "starting" ? (
            <Trans>Opening the microphone…</Trans>
          ) : state === "listening" ? (
            <Trans>Listening. Say something.</Trans>
          ) : state === "hearing" ? (
            <Trans>Listening to you…</Trans>
          ) : state === "thinking" ? (
            <Trans>Thinking…</Trans>
          ) : state === "speaking" ? (
            <Trans>Speaking…</Trans>
          ) : (
            <Trans>Paused while you dictate</Trans>
          )}
        </span>
      </div>
      {(state === "speaking" || state === "thinking") && (
        <Button
          type="button"
          size="icon"
          variant="ghost"
          className="size-7"
          aria-label={t`Stop the answer and listen`}
          title={t`Stop the answer and listen`}
          onClick={onInterrupt}
        >
          <Square size={14} />
        </Button>
      )}
      <Button type="button" size="sm" variant="outline" onClick={() => end?.()}>
        <Trans>End</Trans>
      </Button>
    </div>
  );
}

function StateIcon({ state }: { state: VoiceState }) {
  if (state === "starting" || state === "thinking")
    return <CircleNotch className="size-4 shrink-0 animate-spin" />;
  if (state === "speaking")
    return <SpeakerHigh className="text-foreground size-4 shrink-0" />;
  return (
    <Microphone
      className={
        state === "paused"
          ? "size-4 shrink-0 opacity-45"
          : state === "hearing"
            ? "text-primary size-4 shrink-0"
            : "text-foreground size-4 shrink-0"
      }
    />
  );
}
