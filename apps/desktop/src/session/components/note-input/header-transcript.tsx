import { useLingui } from "@lingui/react/macro";
import { useCallback, useMemo, useState } from "react";

import { CheckCircle, PencilSimple } from "@anlg/ui/components/icons";
import { DancingSticks } from "@anlg/ui/components/ui/dancing-sticks";
import { Spinner } from "@anlg/ui/components/ui/spinner";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { IconHeaderView, copyTextToClipboard } from "./header-shared";
import { TranscriptAudioIcon } from "./header-transcript-icon";

import * as AudioPlayer from "~/audio-player";
import { useSeparateSpeakers } from "~/session/components/note-input/transcript/actions";
import {
  buildTranscriptExportSegments,
  formatTranscriptExportSegments,
} from "~/session/components/note-input/transcript/export-data";
import { getSessionTranscriptRenderRequest } from "~/session/components/note-input/transcript/render-request-hooks";
import { useTranscribeOptions } from "~/session/components/note-input/transcript/transcribe-options-dialog";
import {
  ClearTranscriptDialog,
  TranscriptVersionsDialog,
  useTranscriptVersions,
} from "~/session/components/note-input/transcript/versions";
import { useHasTranscript } from "~/session/components/shared";
import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import {
  type MenuItemDef,
  useNativeContextMenu,
} from "~/shared/hooks/useNativeContextMenu";
import { useListener } from "~/stt/contexts";
import { useSessionTranscriptMetadata } from "~/stt/queries";
import { useStartListeningWithBatchOverride } from "~/stt/useStartListeningWithBatchOverride";
import {
  isMainWebviewWindow,
  requestMainListenerControl,
} from "~/stt/window-control";

export function HeaderViewTranscript({
  isActive,
  isTranscribing,
  editMode = false,
  onEditModeChange,
  onClick = () => {},
  sessionId,
}: {
  isActive: boolean;
  isTranscribing: boolean;
  editMode?: boolean;
  onEditModeChange?: (editMode: boolean) => void;
  onClick?: () => void;
  sessionId: string;
}) {
  const liveState = useTranscriptLiveViewState(sessionId);

  if (!isActive) {
    return (
      <HeaderViewTranscriptButton
        isActive={isActive}
        isTranscribing={isTranscribing}
        onClick={onClick}
        live={liveState.live}
      />
    );
  }

  return (
    <HeaderViewTranscriptActive
      isActive={isActive}
      isTranscribing={isTranscribing}
      editMode={editMode}
      onEditModeChange={onEditModeChange}
      onClick={onClick}
      sessionId={sessionId}
      live={liveState.live}
    />
  );
}

function HeaderViewTranscriptButton({
  isActive,
  isTranscribing,
  onClick,
  onContextMenu,
  live,
  suffixIcon,
  pressed,
}: {
  isActive: boolean;
  isTranscribing: boolean;
  onClick?: () => void;
  onContextMenu?: React.MouseEventHandler<HTMLButtonElement>;
  suffixIcon?: React.ReactNode;
  pressed?: boolean;
  live?: {
    amplitude: number;
    muted: boolean;
  };
}) {
  const { t } = useLingui();

  return (
    <IconHeaderView
      isActive={isActive}
      label={t`Transcript`}
      hoverLabel={undefined}
      icon={
        live ? (
          <HeaderViewTranscriptLiveIcon live={live} />
        ) : isTranscribing ? (
          <Spinner size={16} className="shrink-0" />
        ) : (
          <TranscriptAudioIcon />
        )
      }
      suffixIcon={suffixIcon}
      pressed={pressed}
      onClick={onClick}
      onContextMenu={onContextMenu}
      title={undefined}
      className={cn([
        live
          ? [
              "group/transcript-live",
              isActive
                ? "w-[98px] min-w-[98px] gap-1.5 px-2 @max-[480px]:w-10 @max-[480px]:min-w-10 @max-[480px]:gap-0"
                : null,
            ]
          : null,
      ])}
    />
  );
}

function HeaderViewTranscriptLiveIcon({
  live,
}: {
  live: {
    amplitude: number;
    muted: boolean;
  };
}) {
  return (
    <span className="relative flex size-4 items-center justify-center">
      {live.muted ? (
        <TranscriptAudioIcon />
      ) : (
        <DancingSticks
          amplitude={live.amplitude}
          color="currentColor"
          height={16}
          width={16}
        />
      )}
    </span>
  );
}

function useTranscriptLiveViewState(sessionId: string) {
  const { amplitude, mode, muted } = useListener((state) => {
    const mode = state.getSessionMode(sessionId);
    return {
      amplitude: state.live.amplitude,
      mode,
      muted: state.live.muted,
    };
  });
  return {
    live:
      mode === "active"
        ? {
            amplitude: Math.min(
              Math.hypot(amplitude.mic, amplitude.speaker),
              1,
            ),
            muted,
          }
        : undefined,
  };
}

function HeaderViewTranscriptActive({
  isActive,
  isTranscribing,
  editMode,
  onEditModeChange,
  onClick,
  sessionId,
  live,
}: {
  isActive: boolean;
  isTranscribing: boolean;
  editMode: boolean;
  onEditModeChange?: (editMode: boolean) => void;
  onClick?: () => void;
  sessionId: string;
  live?: {
    amplitude: number;
    muted: boolean;
  };
}) {
  const { t } = useLingui();
  const transcribeOptions = useTranscribeOptions(sessionId);
  const openRetranscribe = transcribeOptions.openRetranscribe;
  const separateSpeakers = useSeparateSpeakers(sessionId);
  const startListening = useStartListeningWithBatchOverride(sessionId);
  const hasTranscript = useHasTranscript(sessionId);
  const transcriptMetadata = useSessionTranscriptMetadata(sessionId);
  const hasVersions = useTranscriptVersions(sessionId).length > 0;
  const [versionsOpen, setVersionsOpen] = useState(false);
  const [clearOpen, setClearOpen] = useState(false);
  const {
    audioExists,
    audioExistsResolved,
    deleteRecording,
    isDeletingRecording,
  } = AudioPlayer.useAudioPlayer();
  const sessionMode = useListener((state) => state.getSessionMode(sessionId));
  const canEdit =
    sessionMode === "inactive" && hasTranscript && Boolean(onEditModeChange);
  const handleClick = useCallback(() => {
    if (canEdit) {
      onEditModeChange?.(!editMode);
      return;
    }

    onClick?.();
  }, [canEdit, editMode, onClick, onEditModeChange]);
  const canCopyTranscript = transcriptMetadata.some((t) => t.hasWords);
  // With several captures the recording's clock no longer matches one
  // transcript's, so only a single-capture note can be separated in place.
  const separableTranscriptId =
    transcriptMetadata.length === 1 && transcriptMetadata[0]!.hasWords
      ? transcriptMetadata[0]!.id
      : null;
  const handleCopyTranscript = useCallback(async () => {
    try {
      const transcriptExportRequest =
        await getSessionTranscriptRenderRequest(sessionId);
      if (!transcriptExportRequest) {
        return;
      }

      const transcriptSegments = await buildTranscriptExportSegments(
        transcriptExportRequest,
      );
      const transcriptText = formatTranscriptExportSegments(transcriptSegments);
      if (!transcriptText) {
        return;
      }

      await copyTextToClipboard(transcriptText, {
        success: t`Transcript copied to clipboard`,
        error: t`Failed to copy transcript`,
      });
    } catch (error) {
      console.error("Failed to copy transcript", error);
      toast.error(t`Failed to copy transcript`);
    }
  }, [sessionId, t]);
  const handleDeleteRecording = useCallback(() => {
    void deleteRecording();
  }, [deleteRecording]);
  const handleResumeListening = useCallback(() => {
    if (!isMainWebviewWindow()) {
      void requestMainListenerControl("start", sessionId);
      return;
    }

    void startListening();
  }, [sessionId, startListening]);
  const hideFillers = useConfigValue("transcript_hide_fillers");
  const setHideFillers = useSetSettingValue("transcript_hide_fillers");
  const showConfidence = useConfigValue("transcript_show_confidence");
  const setShowConfidence = useSetSettingValue("transcript_show_confidence");
  const contextMenu = useMemo<MenuItemDef[]>(() => {
    const items: MenuItemDef[] = [
      {
        id: `copy-transcript-${sessionId}`,
        text: t`Copy`,
        action: () => {
          void handleCopyTranscript();
        },
        disabled: !canCopyTranscript,
      },
    ];

    items.push({
      id: `toggle-fillers-${sessionId}`,
      text: hideFillers
        ? t`Show hesitations (literal transcript)`
        : t`Hide hesitations like “um”`,
      action: () => setHideFillers(!hideFillers),
    });

    items.push({
      id: `toggle-confidence-${sessionId}`,
      text: showConfidence
        ? t`Hide where the model was unsure`
        : t`Show where the model was unsure`,
      action: () => setShowConfidence(!showConfidence),
    });

    if (sessionMode === "inactive" || sessionMode === "running_batch") {
      items.push({
        id: `resume-listening-${sessionId}`,
        text: t`Resume listening`,
        action: handleResumeListening,
      });
    }

    if (audioExistsResolved && sessionMode === "inactive" && audioExists) {
      items.push({
        id: `regenerate-transcript-${sessionId}`,
        text: t`Re-transcribe…`,
        action: openRetranscribe,
      });
      if (separableTranscriptId) {
        items.push({
          id: `separate-speakers-${sessionId}`,
          text: t`Separate speakers`,
          action: () => {
            void separateSpeakers(separableTranscriptId);
          },
        });
      }
    }

    // Switching replaces the transcript a recording or transcription may
    // still be writing to.
    if (hasVersions && sessionMode === "inactive") {
      items.push({
        id: `transcript-versions-${sessionId}`,
        text: t`Transcript versions…`,
        action: () => setVersionsOpen(true),
      });
    }

    if (audioExists) {
      items.push({
        id: `delete-recording-${sessionId}`,
        text: t`Delete recording`,
        action: handleDeleteRecording,
        disabled: isDeletingRecording,
      });
    }

    if (hasTranscript && sessionMode === "inactive") {
      items.push({
        id: `clear-transcript-${sessionId}`,
        text: t`Clear transcript…`,
        action: () => setClearOpen(true),
      });
    }

    return items;
  }, [
    audioExists,
    audioExistsResolved,
    canCopyTranscript,
    hasTranscript,
    hasVersions,
    handleCopyTranscript,
    handleDeleteRecording,
    handleResumeListening,
    hideFillers,
    isDeletingRecording,
    openRetranscribe,
    separableTranscriptId,
    separateSpeakers,
    sessionMode,
    sessionId,
    setHideFillers,
    setShowConfidence,
    showConfidence,
    t,
  ]);
  const showContextMenu = useNativeContextMenu(contextMenu);

  return (
    <>
      {transcribeOptions.dialog}
      {clearOpen && (
        <ClearTranscriptDialog
          sessionId={sessionId}
          onClose={() => setClearOpen(false)}
        />
      )}
      {versionsOpen && (
        <TranscriptVersionsDialog
          sessionId={sessionId}
          onClose={() => setVersionsOpen(false)}
        />
      )}
      <HeaderViewTranscriptButton
        isActive={isActive}
        isTranscribing={isTranscribing}
        onClick={handleClick}
        onContextMenu={showContextMenu}
        live={live}
        suffixIcon={
          canEdit ? (
            editMode ? (
              <CheckCircle aria-hidden className="size-3.5" />
            ) : (
              <PencilSimple aria-hidden className="size-3.5" />
            )
          ) : undefined
        }
        pressed={canEdit ? editMode : undefined}
      />
    </>
  );
}
