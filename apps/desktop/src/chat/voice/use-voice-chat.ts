import { useLingui } from "@lingui/react/macro";
import { Channel } from "@tauri-apps/api/core";
import type { ChatStatus } from "ai";
import { useEffect, useRef } from "react";

import {
  commands as dictation,
  type RecordingUpdate,
} from "@anlg/plugin-dictation";
import { commands as permissions } from "@anlg/plugin-permissions";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  type TurnUpdate,
  VoiceConversation,
  type VoiceEnd,
} from "./conversation";
import { systemSpeaker } from "./speech";
import { takeVoiceChatRequest, useVoiceChat } from "./state";

import type { AnlgUIMessage } from "~/chat/types";
import { useDictationStatus } from "~/dictation/state";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useConfigValue } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";
import { useTabs } from "~/store/zustand/tabs";
import { getTranscriptionLanguages } from "~/stt/capabilities";
import { useMicrophoneDevice } from "~/stt/microphone-priority";
import { useRunBatch } from "~/stt/useRunBatch";

/** Quiet this long after someone talked ends what they were saying. */
const TURN_SILENCE_MS = 1_200;

const TURN_UPDATES: Partial<Record<RecordingUpdate["type"], TurnUpdate>> = {
  speechStarted: "speechStarted",
  silence: "ended",
  timeLimit: "ended",
  interrupted: "ended",
  yielded: "yielded",
};

const meetingRecords = () => {
  const { live } = listenerStore.getState();
  return live.status !== "inactive" || live.loading;
};

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/** The answer to the last message, as far as it is written. */
function lastAnswer(messages: AnlgUIMessage[]) {
  const last = messages[messages.length - 1];
  if (last?.role !== "assistant") return { id: null, text: "" };
  return {
    id: last.id,
    text: last.parts
      .flatMap((part) => (part.type === "text" ? [part.text] : []))
      .join("\n\n"),
  };
}

/**
 * Talking with the chat hands-free. It starts only from its button or its
 * shortcut, and ends when the chat closes or changes, a meeting starts
 * recording, or nobody talks for a minute. Nothing it hears is kept.
 */
export function useVoiceConversation({
  messages,
  status,
  error,
  send,
  stopAnswer,
}: {
  messages: AnlgUIMessage[];
  status: ChatStatus;
  error?: Error;
  send: (text: string) => void;
  stopAnswer: () => void;
}) {
  const { t } = useLingui();
  const owner = useRef(`voice-chat-${crypto.randomUUID()}`).current;
  const main = useConfigValue("ai_language");
  const spoken = useConfigValue("spoken_languages");
  const latest = {
    send,
    stopAnswer,
    runBatch: useRunBatch(owner),
    microphone: useMicrophoneDevice(),
    avoidBluetooth: useConfigValue("dictation_avoid_bluetooth_microphone"),
    replacements: useConfigValue("personalization_dictionary_replacements"),
    languages: [...new Set(getTranscriptionLanguages(main, spoken))],
    main,
  };
  const current = useRef(latest);
  current.current = latest;
  const conversation = useRef<VoiceConversation | null>(null);
  const starting = useRef(false);

  const transcribe = async () => {
    const recorded = unwrap(await dictation.stopRecording(owner));
    try {
      // Models invent words for a noise that isn't speech.
      if (recorded.speech === "none") return "";
      let text = "";
      await current.current.runBatch(recorded.filePath, {
        deferAudioFinalization: true,
        handlePersist: (words) => {
          text = words
            .slice()
            .sort((left, right) => left.start_ms - right.start_ms)
            .map((word) => word.text)
            .join("")
            .replace(/\s+/gu, " ")
            .trim();
        },
        keywords: [],
        notifyOnCompletion: false,
        numSpeakers: 1,
      });
      const { replacements } = current.current;
      return text && replacements?.length
        ? await dictation.applyDictationReplacements(text, replacements)
        : text;
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (/no speech|empty transcript/iu.test(message)) return "";
      throw error;
    } finally {
      await dictation.discardRecording(recorded.filePath).catch(console.error);
    }
  };

  const ended = (end: VoiceEnd) => {
    conversation.current = null;
    useVoiceChat.setState({ state: null, end: null });
    if (end.reason === "quiet")
      toast(t`Voice chat ended because nobody was talking.`);
    if (end.reason !== "failed") return;
    console.error("[voice-chat]", end.error);
    toast.error(t`Voice chat ended`, {
      description: localizeExternalMessage(
        end.error instanceof Error ? end.error.message : String(end.error),
      ),
    });
  };

  const start = async () => {
    if (conversation.current || starting.current) return;
    if (meetingRecords()) {
      toast(
        t`Voice chat isn't available while a meeting records, so the meeting keeps the microphone.`,
      );
      return;
    }
    if (useDictationStatus.getState().capturing) {
      toast(t`Finish dictating before you start a voice chat.`);
      return;
    }
    starting.current = true;
    try {
      const [speaker, systemAudio] = await Promise.all([
        systemSpeaker(),
        // Only checked: talking over an answer isn't worth asking for it.
        permissions.checkPermission("systemAudio").catch(() => null),
      ]);
      // Finding a voice takes a moment, in which these may have begun.
      if (
        !mounted.current ||
        meetingRecords() ||
        useDictationStatus.getState().capturing ||
        useTabs.getState().chatMode === "FloatingClosed"
      )
        return;
      if (!speaker) {
        toast.error(t`This computer has no voice to read answers aloud`, {
          description: t`Install one in your system's settings. On Linux, install speech-dispatcher or espeak-ng.`,
        });
        return;
      }
      let language: Promise<string> | null = null;
      const started = new VoiceConversation({
        canInterrupt:
          systemAudio?.status === "ok" && systemAudio.data === "authorized",
        listen: async (withoutEcho, onUpdate) => {
          const { microphone, avoidBluetooth } = current.current;
          unwrap(
            await dictation.startVoiceTurn(
              microphone || null,
              owner,
              avoidBluetooth ?? null,
              withoutEcho,
              TURN_SILENCE_MS,
              new Channel<RecordingUpdate>((update) => {
                const turn = TURN_UPDATES[update.type];
                if (turn) onUpdate(turn);
                else if (update.type === "microphoneSilent" && !withoutEcho)
                  toast.warning(
                    t`Your microphone seems muted. Check its mute switch or input volume.`,
                  );
              }),
            ),
          );
        },
        cancel: async () => {
          unwrap(await dictation.cancelRecording(owner));
        },
        transcribe,
        send: (text) => {
          language = null;
          current.current.send(text);
        },
        stopAnswer: () => current.current.stopAnswer(),
        say: async (sentence, wanted) => {
          const { languages, main } = current.current;
          // The whole answer is read in the language it begins in.
          language ??= dictation
            .detectDictationLanguage(sentence, languages)
            .catch(() => null)
            .then((detected) => detected ?? main);
          const answerLanguage = await language;
          if (wanted()) await speaker.say(sentence, answerLanguage);
        },
        hush: speaker.hush,
        onState: (state) => useVoiceChat.setState({ state }),
        onEnd: ended,
      });
      conversation.current = started;
      useVoiceChat.setState({ state: "starting", end: () => started.end() });
      void started.start();
    } finally {
      starting.current = false;
    }
  };

  const mounted = useRef(true);
  const startRef = useRef(start);
  startRef.current = start;
  useMountEffect(() => {
    mounted.current = true;
    const startIfAsked = () => {
      if (takeVoiceChatRequest()) void startRef.current();
    };
    startIfAsked();
    const subscriptions = [
      useVoiceChat.subscribe((state) => {
        if (state.requestedAt !== null) startIfAsked();
      }),
      useTabs.subscribe((state) => {
        if (state.chatMode === "FloatingClosed") conversation.current?.end();
      }),
      listenerStore.subscribe(() => {
        if (!conversation.current || !meetingRecords()) return;
        conversation.current.end();
        toast(t`Voice chat ended because a meeting started recording.`);
      }),
      useDictationStatus.subscribe((state, previous) => {
        if (state.capturing === previous.capturing) return;
        if (state.capturing) conversation.current?.pause();
        else conversation.current?.resume();
      }),
    ];
    return () => {
      mounted.current = false;
      for (const unsubscribe of subscriptions) unsubscribe();
      conversation.current?.end();
    };
  });

  const { id, text } = lastAnswer(messages);
  const done = status === "ready" || status === "error";
  // The conversation follows the chat, which only React hears from.
  useEffect(() => {
    conversation.current?.answer({
      id,
      text,
      done,
      ...(status === "error" && { error: error ?? new Error("failed") }),
    });
  }, [id, text, done, status, error]);

  return {
    start: () => void start(),
    interrupt: () => conversation.current?.interrupt(),
  };
}
