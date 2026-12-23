import { useRouteContext } from "@tanstack/react-router";
import { useCallback, useEffect, useRef } from "react";

import {
  loadNoteLanguageModel,
  useNoteModelFactory,
  useOwnLLMConnection,
} from "~/ai/hooks";
import { AnnotateLifecycle, AnnotateRetention } from "~/annotate/lifecycle";
import { AutomationsLifecycle } from "~/automations/lifecycle";
import { CaptureLifecycle } from "~/capture/lifecycle";
import { useSessionTab } from "~/chat/components/use-session-tab";
import { buildChatTools } from "~/chat/tools";
import { searchContacts } from "~/contacts/queries";
import { useRegisterTools } from "~/contexts/tool";
import { ActionShortcutsLifecycle } from "~/dictation/action-shortcuts";
import { AddToDictionaryLifecycle } from "~/dictation/add-to-dictionary";
import { AutocompleteLifecycle } from "~/dictation/autocomplete";
import { DictationHistoryRetention } from "~/dictation/history/retention";
import { DictationLifecycle } from "~/dictation/lifecycle";
import { PasteLastLifecycle } from "~/dictation/paste-last";
import { DictationPresetLifecycle } from "~/dictation/preset-switch";
import { RecentDictationsTray } from "~/dictation/recent-tray";
import { ShortcutPauseSync } from "~/dictation/shortcut-pause";
import { TypedTextLifecycle } from "~/dictation/typed-text";
import { takePendingWelcomeSession } from "~/onboarding/welcome-note";
import { ScreenHistoryLifecycle } from "~/screen-history/lifecycle";
import { useSearchEngine } from "~/search/contexts/engine";
import { initEnhancerService } from "~/services/enhancer";
import { TranscriptRetention } from "~/services/transcript-retention";
import { LiveChaptersLifecycle } from "~/session/chapters/lifecycle";
import { TrashPurge } from "~/session/trash-purge";
import { McpServerLifecycle } from "~/settings/developers/mcp-server";
import { NetworkProxyLifecycle } from "~/settings/general/network-proxy";
import { AgentNotices } from "~/settings/servers/agent-notices";
import { AgentPrivacySync } from "~/settings/servers/agent-privacy-sync";
import { MeetingUploads } from "~/settings/servers/meeting-uploads";
import { useConfigValue } from "~/shared/config";
import { useDesktopTabLifecycle } from "~/shared/desktop-tab-lifecycle";
import { PrivacyModeLifecycle } from "~/shared/privacy-mode";
import { ShortcutsAppLifecycle } from "~/shared/shortcuts-app";
import { folderIdForNewNote, useSidebarNotes } from "~/sidebar/note-filter";
import { NoteSendingLifecycle } from "~/spaces/lifecycle";
import { useTabs } from "~/store/zustand/tabs";
import { BatchTranscriptionRecovery } from "~/stt/batch-transcription-recovery";
import { BrowserMeetingLifecycle } from "~/stt/browser-meeting/lifecycle";
import { LiveCaptureRecovery } from "~/stt/live-capture-recovery";
import { MeetingAudioSourceSync } from "~/stt/meeting-audio-source";
import { MeetingModelPrewarm } from "~/stt/meeting-model-prewarm";
import { MeetingScreenDescriber } from "~/stt/meeting-screen-describer";
import { MeetingShortcutLifecycle } from "~/stt/meeting-shortcut";
import { MicrophoneDevicesWatch } from "~/stt/microphone-priority";
import { RecordingImportWorker } from "~/stt/recording-import";
import { TranscriptionApiLifecycle } from "~/stt/transcription-api/lifecycle";
import { VirtualMicrophoneLifecycle } from "~/stt/virtual-microphone";
import { WatchedFolderWorker } from "~/stt/watched-folder";
import { MainListenerControlBridge } from "~/stt/window-control";
import { WindowRecordingDrop } from "~/stt/window-recording-drop";
import { WordRadarLifecycle } from "~/stt/word-radar-lifecycle";

export function useClassicMainLifecycle() {
  const openNew = useTabs((state) => state.openNew);

  const openDefaultEmptyTab = useCallback(() => {
    openNew({ type: "empty" });
  }, [openNew]);

  const openPendingWelcomeTab = useCallback(() => {
    const welcomeSessionId = takePendingWelcomeSession();
    if (welcomeSessionId) {
      openNew({ type: "sessions", id: welcomeSessionId });
    }
  }, [openNew]);

  useDesktopTabLifecycle({
    onEmpty: openDefaultEmptyTab,
    onInitialized: openPendingWelcomeTab,
    onZeroTabs: openDefaultEmptyTab,
  });
}

export function ClassicMainServices() {
  return (
    <>
      <NetworkProxyLifecycle />
      <LiveCaptureRecovery />
      <BatchTranscriptionRecovery />
      <RecordingImportWorker />
      <WindowRecordingDrop />
      <WatchedFolderWorker />
      <MainListenerControlBridge />
      <ShortcutPauseSync />
      <PrivacyModeLifecycle />
      <ShortcutsAppLifecycle />
      <MicrophoneDevicesWatch />
      <DictationLifecycle />
      <PasteLastLifecycle />
      <TypedTextLifecycle />
      <AutocompleteLifecycle />
      <MeetingShortcutLifecycle />
      <MeetingModelPrewarm />
      <MeetingAudioSourceSync />
      <DictationPresetLifecycle />
      <ActionShortcutsLifecycle />
      <RecentDictationsTray />
      <AddToDictionaryLifecycle />
      <DictationHistoryRetention />
      <TrashPurge />
      <TranscriptRetention />
      <AnnotateLifecycle />
      <AnnotateRetention />
      <CaptureLifecycle />
      <NoteSendingLifecycle />
      <MeetingUploads />
      <ScreenHistoryLifecycle />
      <ToolRegistration />
      <EnhancerInit />
      <LiveChaptersLifecycle />
      <MeetingScreenDescriber />
      <WordRadarLifecycle />
      <TranscriptionApiLifecycle />
      <McpServerLifecycle />
      <AgentNotices />
      <AgentPrivacySync />
      <BrowserMeetingLifecycle />
      <VirtualMicrophoneLifecycle />
      <AutomationsLifecycle />
    </>
  );
}

function ToolRegistration() {
  const { search } = useSearchEngine();

  const getContactSearchResults = searchContacts;

  const { getSessionId, getEnhancedNoteId } = useSessionTab();
  const getFolderFilter = useCallback(() => {
    const { noteFilter, folderFilter } = useSidebarNotes.getState();
    return folderIdForNewNote(noteFilter, folderFilter) ?? null;
  }, []);
  const openEditTab = useCallback((requestId: string) => {
    useTabs.getState().openNew({ type: "edit", requestId });
  }, []);

  useRegisterTools(
    "chat-general",
    () =>
      buildChatTools({
        search,
        getContactSearchResults,
        getSessionId,
        getFolderFilter,
        getEnhancedNoteId,
        openEditTab,
      }),
    [
      search,
      getContactSearchResults,
      getSessionId,
      getFolderFilter,
      getEnhancedNoteId,
      openEditTab,
    ],
  );

  return null;
}

function EnhancerInit() {
  const { aiTaskStore } = useRouteContext({
    from: "__root__",
  });

  const { conn } = useOwnLLMConnection();
  const modelFor = useNoteModelFactory();
  const selectedTemplateId = useConfigValue("selected_template_id");
  const autoSummary = useConfigValue("auto_summary");

  const connRef = useRef(conn);
  connRef.current = conn;
  const modelForRef = useRef(modelFor);
  modelForRef.current = modelFor;
  const autoSummaryRef = useRef(autoSummary);
  autoSummaryRef.current = autoSummary;
  const templateIdRef = useRef(selectedTemplateId);
  templateIdRef.current = selectedTemplateId;

  useEffect(() => {
    if (!aiTaskStore) return;

    const service = initEnhancerService({
      aiTaskStore,
      getModel: (sessionId) =>
        loadNoteLanguageModel(sessionId, connRef.current),
      getModelFor: (choice, sessionId) =>
        modelForRef.current(choice, sessionId),
      getSelectedTemplateId: () => templateIdRef.current || undefined,
      isAutoSummaryOn: () => autoSummaryRef.current !== false,
    });

    return () => service.dispose();
  }, [aiTaskStore]);

  return null;
}
