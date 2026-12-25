import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import {
  AppWindow,
  ArrowsClockwise,
  CalendarBlank,
  ClockCounterClockwise,
  DotsThree,
  FileArrowDown,
  FileText,
  FolderOpen,
  Link,
  MusicNote,
  PictureInPicture,
  Code,
  Cpu,
  UsersThree,
  Waveform,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  AppFloatingPanel,
  appFloatingMenuPanelClassName,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { toast } from "@anlg/ui/components/ui/toast";

import { MetadataPanelContent } from "../metadata";
import { AgentAccessDialog } from "./agent-access-dialog";
import { AlwaysOnTop } from "./always-on-top";
import { AppLogDialog, AppLogMenuItem } from "./app-log-dialog";
import { AssignSpeakersDialog } from "./assign-speakers-dialog";
import { DeleteNote } from "./delete";
import { ExportModal } from "./export-modal";
import { FullWidth } from "./full-width";
import { Listening } from "./listening";
import { LockNote } from "./lock-note";
import { SensitiveNote } from "./sensitive-note";
import { TrimRecordingDialog } from "./trim-recording-dialog";

import { useAudioPlayer } from "~/audio-player";
import { prepareCodingAgent } from "~/coding-agent/terminals";
import { DEVICE_AUTH_REASON } from "~/lock/auth";
import { isLockedFlag } from "~/lock/flag";
import { useAppLock } from "~/lock/store";
import { isFloatingBarSupported } from "~/meeting-float/support";
import { useTranscribeOptions } from "~/session/components/note-input/transcript/transcribe-options-dialog";
import {
  useCurrentNoteHasContent,
  useHasTranscript,
} from "~/session/components/shared";
import { VersionHistoryDialog } from "~/session/components/version-history-dialog";
import { GeneratedDocumentsDialog } from "~/session/documents/dialog";
import { FollowUpPickerDialog } from "~/session/follow-up/picker-dialog";
import { useSession } from "~/session/queries";
import { openStandaloneNoteWindow } from "~/session/window";
import { useSetSettingValue } from "~/settings/queries";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import type { EditorView } from "~/store/zustand/tabs/schema";
import { useListener } from "~/stt/contexts";
import { useUploadFile } from "~/stt/useUploadFile";

export function OverflowButton({
  allowListening = true,
  standaloneWindow = false,
  sessionId,
  currentView,
}: {
  allowListening?: boolean;
  standaloneWindow?: boolean;
  sessionId: string;
  currentView: EditorView;
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const [isExportModalOpen, setIsExportModalOpen] = useState(false);
  const [hasOpenedExportModal, setHasOpenedExportModal] = useState(false);
  const [exportOpenCount, setExportOpenCount] = useState(0);
  const [isAssignSpeakersOpen, setIsAssignSpeakersOpen] = useState(false);
  const [assignSpeakersOpenCount, setAssignSpeakersOpenCount] = useState(0);
  const [isTrimOpen, setIsTrimOpen] = useState(false);
  const [trimOpenCount, setTrimOpenCount] = useState(0);
  const [isVersionHistoryOpen, setIsVersionHistoryOpen] = useState(false);
  const [hasOpenedVersionHistory, setHasOpenedVersionHistory] = useState(false);
  const [isDocumentsOpen, setIsDocumentsOpen] = useState(false);
  const [hasOpenedDocuments, setHasOpenedDocuments] = useState(false);
  const [isFollowUpPickerOpen, setIsFollowUpPickerOpen] = useState(false);
  const [followUpPickerOpenCount, setFollowUpPickerOpenCount] = useState(0);
  const hasTranscript = useHasTranscript(sessionId);
  const currentNoteHasContent = useCurrentNoteHasContent(
    sessionId,
    currentView,
  );
  const session = useSession(sessionId);
  const noteLocked = session == null || isLockedFlag(session.locked);
  const { audioExists, audioExistsResolved } = useAudioPlayer();
  const { uploadTranscript } = useUploadFile(sessionId);
  const transcribeOptions = useTranscribeOptions(sessionId);
  const sessionMode = useListener((state) => state.getSessionMode(sessionId));
  const showFloatingBar = useConfigValue("show_floating_bar");
  const setShowFloatingBar = useSetSettingValue("show_floating_bar");
  const isMeetingInProgress =
    sessionMode === "active" || sessionMode === "finalizing";
  const showListeningAction = allowListening;
  const showRetranscribeAction =
    audioExistsResolved && sessionMode === "inactive" && audioExists;
  const showUploadActions =
    audioExistsResolved &&
    !audioExists &&
    !hasTranscript &&
    !currentNoteHasContent &&
    !isMeetingInProgress;
  const showAudioInFolder = audioExistsResolved && audioExists;
  const showAssignSpeakers = hasTranscript && sessionMode === "inactive";
  const showAudioLabel =
    platform() === "macos"
      ? t`Show Audio in Finder`
      : platform() === "windows"
        ? t`Show Audio in Explorer`
        : t`Show Audio in Folder`;
  const canToggleFloatingBar =
    isFloatingBarSupported() && allowListening && sessionMode === "active";
  const hasRecordingActions =
    showListeningAction ||
    showRetranscribeAction ||
    showUploadActions ||
    showAudioInFolder;
  const openExportModal = () => {
    setOpen(false);
    setHasOpenedExportModal(true);
    setExportOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsExportModalOpen(true));
  };
  const openAssignSpeakers = () => {
    setOpen(false);
    setAssignSpeakersOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsAssignSpeakersOpen(true));
  };
  const [appLogOpenCount, setAppLogOpenCount] = useState(0);
  const [isAppLogOpen, setIsAppLogOpen] = useState(false);
  const openAppLog = () => {
    setOpen(false);
    setAppLogOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsAppLogOpen(true));
  };
  const [agentAccessOpenCount, setAgentAccessOpenCount] = useState(0);
  const [isAgentAccessOpen, setIsAgentAccessOpen] = useState(false);
  const openAgentAccess = () => {
    setOpen(false);
    setAgentAccessOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsAgentAccessOpen(true));
  };
  const openTrim = () => {
    setOpen(false);
    setTrimOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsTrimOpen(true));
  };
  const openVersionHistory = () => {
    setOpen(false);
    setHasOpenedVersionHistory(true);
    requestAnimationFrame(() => setIsVersionHistoryOpen(true));
  };
  const openDocuments = () => {
    setOpen(false);
    setHasOpenedDocuments(true);
    requestAnimationFrame(() => setIsDocumentsOpen(true));
  };
  const openFollowUpPicker = () => {
    setOpen(false);
    setFollowUpPickerOpenCount((count) => count + 1);
    requestAnimationFrame(() => setIsFollowUpPickerOpen(true));
  };
  const handleUploadAudio = () => {
    setOpen(false);
    requestAnimationFrame(transcribeOptions.openUpload);
  };
  const handleUploadTranscript = () => {
    setOpen(false);
    uploadTranscript();
  };
  const handleRetranscribe = () => {
    setOpen(false);
    requestAnimationFrame(transcribeOptions.openRetranscribe);
  };
  const handleShowAudioInFolder = async () => {
    setOpen(false);
    if (noteLocked) {
      const ok = await useAppLock
        .getState()
        .authenticate(DEVICE_AUTH_REASON.openApp);
      if (!ok) return;
    }
    const exists = await fsSyncCommands.audioExist(sessionId);
    if (exists.status !== "ok" || !exists.data) {
      toast.error(t`Recording not found. It may have been deleted.`, {
        id: `show-audio-missing-${sessionId}`,
      });
      return;
    }
    const dir = await fsSyncCommands.sessionDir(sessionId);
    if (dir.status === "ok") {
      await openerCommands.openPath(dir.data, null);
    }
  };
  // The session keeps both channels: transcription tells speakers apart by
  // them, so the mix is only ever a copy.
  const exportAudio = useMutation({
    mutationFn: async () => {
      if (noteLocked) {
        const ok = await useAppLock
          .getState()
          .authenticate(DEVICE_AUTH_REASON.openApp);
        if (!ok) return;
      }
      const name =
        (session?.title ?? "").trim().replace(/[<>:"/\\|?*]/g, "_") ||
        t`Recording`;
      const target = await save({
        defaultPath: `${name}.mp3`,
        filters: [{ name: "MP3", extensions: ["mp3"] }],
      });
      if (!target) return;
      const result = await fsSyncCommands.audioExportSingleTrack(
        sessionId,
        target,
      );
      if (result.status === "error") throw new Error(result.error);
    },
    onError: (error) => {
      toast.error(t`The audio could not be exported`, {
        id: `export-audio-failed-${sessionId}`,
        description: error.message,
      });
    },
  });
  const handleExportAudio = () => {
    setOpen(false);
    exportAudio.mutate();
  };
  const handleToggleFloatingBar = () => {
    setOpen(false);
    setShowFloatingBar(!showFloatingBar);
  };
  const handleOpenCodingAgent = () => {
    setOpen(false);
    prepareCodingAgent({ sessionId });
  };
  const handleOpenStandaloneWindow = () => {
    setOpen(false);
    void openStandaloneNoteWindow(sessionId);
  };

  return (
    <>
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <DropdownMenuTrigger asChild>
          <Button
            size="icon"
            variant="ghost"
            data-tauri-drag-region="false"
            aria-label={t`More`}
            className="text-muted-foreground hover:text-foreground [&_svg]:size-4"
          >
            <DotsThree className="size-4" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent variant="app" align="end" className="w-56">
          <AppFloatingPanel className={appFloatingMenuPanelClassName}>
            <DropdownMenuSub>
              <DropdownMenuSubTrigger className="cursor-pointer">
                <CalendarBlank />
                <span>
                  <Trans>Meeting info</Trans>
                </span>
              </DropdownMenuSubTrigger>
              <DropdownMenuPortal>
                <DropdownMenuSubContent
                  variant="app"
                  className="w-72 overflow-hidden"
                >
                  <MetadataPanelContent sessionId={sessionId} />
                </DropdownMenuSubContent>
              </DropdownMenuPortal>
            </DropdownMenuSub>
            <DropdownMenuItem
              onClick={openVersionHistory}
              className="cursor-pointer"
            >
              <ClockCounterClockwise />
              <span>
                <Trans>Version history</Trans>
              </span>
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={openDocuments}
              className="cursor-pointer"
            >
              <FileText />
              <span>
                <Trans>Documents…</Trans>
              </span>
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={openFollowUpPicker}
              className="cursor-pointer"
            >
              <Link />
              <span>
                <Trans>Continue from a previous meeting…</Trans>
              </span>
            </DropdownMenuItem>
            <AppLogMenuItem sessionId={sessionId} onOpen={openAppLog} />
            <DropdownMenuSeparator />
            {showListeningAction && (
              <Listening
                sessionId={sessionId}
                resume={audioExists || hasTranscript}
              />
            )}
            {showRetranscribeAction && (
              <DropdownMenuItem
                onClick={handleRetranscribe}
                className="cursor-pointer"
              >
                <ArrowsClockwise />
                <span>
                  <Trans>Re-transcribe…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {showUploadActions && (
              <>
                <DropdownMenuItem
                  onClick={handleUploadAudio}
                  className="cursor-pointer"
                >
                  <Waveform />
                  <span>
                    <Trans>Upload audio…</Trans>
                  </span>
                </DropdownMenuItem>
                <DropdownMenuItem
                  onClick={handleUploadTranscript}
                  className="cursor-pointer"
                >
                  <FileText />
                  <span>
                    <Trans>Upload transcript</Trans>
                  </span>
                </DropdownMenuItem>
              </>
            )}
            {showAudioInFolder && (
              <DropdownMenuItem
                onClick={handleShowAudioInFolder}
                className="cursor-pointer"
              >
                <FolderOpen />
                <span>{showAudioLabel}</span>
              </DropdownMenuItem>
            )}
            {showAudioInFolder && (
              <DropdownMenuItem
                onClick={handleExportAudio}
                disabled={exportAudio.isPending}
                className="cursor-pointer"
              >
                <MusicNote />
                <span>
                  <Trans>Export Audio as One Track…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {showRetranscribeAction && (
              <DropdownMenuItem onClick={openTrim} className="cursor-pointer">
                <Waveform />
                <span>
                  <Trans>Trim or Clip Recording…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {showAssignSpeakers && (
              <DropdownMenuItem
                onClick={openAssignSpeakers}
                className="cursor-pointer"
              >
                <UsersThree />
                <span>
                  <Trans>Assign speakers…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {(hasRecordingActions || showAssignSpeakers) && (
              <DropdownMenuSeparator />
            )}
            <DropdownMenuItem
              onClick={openExportModal}
              className="cursor-pointer"
            >
              <FileArrowDown />
              <span>
                <Trans>Export</Trans>
              </span>
            </DropdownMenuItem>
            {!standaloneWindow && !isAppStoreBuild() && (
              <DropdownMenuItem
                onClick={handleOpenCodingAgent}
                disabled={session == null || session.sensitive === true}
                className="cursor-pointer"
              >
                <Code />
                <span>
                  <Trans>Open in Coding Agent…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {!isAppStoreBuild() && (
              <DropdownMenuItem
                onClick={openAgentAccess}
                disabled={session == null || session.sensitive === true}
                className="cursor-pointer"
              >
                <Cpu />
                <span>
                  <Trans>Give an agent access…</Trans>
                </span>
              </DropdownMenuItem>
            )}
            <DropdownMenuSeparator />
            {!standaloneWindow && (
              <DropdownMenuItem
                onClick={handleOpenStandaloneWindow}
                className="cursor-pointer"
              >
                <AppWindow />
                <span>
                  <Trans>Open in New Window</Trans>
                </span>
              </DropdownMenuItem>
            )}
            {canToggleFloatingBar && (
              <DropdownMenuItem
                onClick={handleToggleFloatingBar}
                className="cursor-pointer"
              >
                <PictureInPicture />
                <span>
                  {showFloatingBar ? (
                    <Trans>Hide floating bar</Trans>
                  ) : (
                    <Trans>Show floating bar</Trans>
                  )}
                </span>
              </DropdownMenuItem>
            )}
            <AlwaysOnTop />
            <FullWidth />
            <DropdownMenuSeparator />
            <LockNote sessionId={sessionId} />
            <SensitiveNote sessionId={sessionId} />
            <DeleteNote sessionId={sessionId} />
          </AppFloatingPanel>
        </DropdownMenuContent>
      </DropdownMenu>
      {hasOpenedExportModal && (
        <ExportModal
          key={exportOpenCount}
          sessionId={sessionId}
          currentView={currentView}
          open={isExportModalOpen}
          onOpenChange={setIsExportModalOpen}
        />
      )}
      {assignSpeakersOpenCount > 0 && (
        <AssignSpeakersDialog
          key={assignSpeakersOpenCount}
          sessionId={sessionId}
          open={isAssignSpeakersOpen}
          onOpenChange={setIsAssignSpeakersOpen}
        />
      )}
      {trimOpenCount > 0 && (
        <TrimRecordingDialog
          key={trimOpenCount}
          sessionId={sessionId}
          open={isTrimOpen}
          onOpenChange={setIsTrimOpen}
        />
      )}
      {agentAccessOpenCount > 0 && (
        <AgentAccessDialog
          key={`agent-access-${agentAccessOpenCount}`}
          sessionId={sessionId}
          open={isAgentAccessOpen}
          onOpenChange={setIsAgentAccessOpen}
        />
      )}
      {appLogOpenCount > 0 && (
        <AppLogDialog
          key={appLogOpenCount}
          sessionId={sessionId}
          open={isAppLogOpen}
          onOpenChange={setIsAppLogOpen}
        />
      )}
      {followUpPickerOpenCount > 0 && (
        <FollowUpPickerDialog
          key={followUpPickerOpenCount}
          sessionId={sessionId}
          open={isFollowUpPickerOpen}
          onOpenChange={setIsFollowUpPickerOpen}
        />
      )}
      {hasOpenedDocuments && (
        <GeneratedDocumentsDialog
          sessionId={sessionId}
          open={isDocumentsOpen}
          onOpenChange={setIsDocumentsOpen}
        />
      )}
      {hasOpenedVersionHistory && (
        <VersionHistoryDialog
          sessionId={sessionId}
          open={isVersionHistoryOpen}
          onOpenChange={setIsVersionHistoryOpen}
        />
      )}
      {transcribeOptions.dialog}
    </>
  );
}
