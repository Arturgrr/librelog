import { useLingui } from "@lingui/react/macro";
import type { EditorView } from "prosemirror-view";
import { forwardRef, useCallback, useMemo, useRef, useState } from "react";

import { parseJsonContent } from "@anlg/editor/markdown";
import {
  NoteEditor,
  type JSONContent,
  type NoteEditorRef,
  normalizePortableAttachmentUrls,
} from "@anlg/editor/note";
import { Plus } from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import { AudioDropTarget } from "./audio-drop-target";
import { CreateBriefSuggestion } from "./create-brief-suggestion";
import { useNoteFileHandlerConfig } from "./file-handler";
import { MeetingCaptures } from "./meeting-captures";
import { MeetingChatHighlights } from "./meeting-chat-highlights";
import { MeetingScreenGallery } from "./meeting-screen-gallery";
import { MeetingScreenVideoPlayer } from "./meeting-screen-video";

import { useAudioPlayer } from "~/audio-player";
import { useMeetingCaptures } from "~/capture/meeting-captures";
import { AppLinkView } from "~/editor-bridge/app-link-view";
import { useHashtagConfig } from "~/editor-bridge/hashtag-config";
import { useMentionConfig } from "~/editor-bridge/mention-config";
import { openEditorLink } from "~/editor-bridge/open-editor-link";
import { sessionMentionDropConfig } from "~/editor-bridge/session-mention-drop";
import { SessionNodeView } from "~/editor-bridge/session-view";
import { useCanShowTranscript } from "~/session/components/shared";
import { useAttachmentResolver } from "~/session/hooks/useAttachmentResolver";
import { useCreatePreMeetingBrief } from "~/session/hooks/useCreatePreMeetingBrief";
import { useSessionParticipants, useUpdateSession } from "~/session/queries";
import type { AppliedTemplateSnapshot } from "~/session/queries/types";
import { removeDocumentTitle } from "~/session/title-content";
import { useListener } from "~/stt/contexts";
import {
  TemplateIconGlyph,
  type UserTemplate,
  useCreateTemplate,
  useOpenTemplatesTab,
  useUserTemplates,
} from "~/templates";

const extraNodeViews = { appLink: AppLinkView, session: SessionNodeView };
const noop = () => {};
const defaultSuggestedTemplateIds = [
  "default-project-kickoff",
  "default-daily-standup",
  "default-one-on-one-meeting",
];
// Structural check: any block beyond a single empty paragraph (checkbox, list,
// extra empty lines) counts as content, unlike the text-based hasStoredNoteContent
function isPristineNoteDoc(doc: JSONContent): boolean {
  const content = doc.content ?? [];
  if (content.length === 0) return true;
  if (content.length > 1) return false;
  const node = content[0];
  return node.type === "paragraph" && !node.content?.length;
}

const contextualTemplateRules = [
  {
    id: "default-sales-discovery-call",
    pattern:
      /\b(sales|discovery|demo|prospect|lead|client|customer|pipeline|qualification|qualifying|pitch)\b/i,
  },
  {
    id: "default-project-kickoff",
    pattern: /\b(kickoff|kick-off|project launch)\b/i,
  },
  {
    id: "default-daily-standup",
    pattern: /\b(standup|stand-up|daily sync|scrum)\b/i,
  },
  {
    id: "default-one-on-one-meeting",
    pattern: /\b(1:1|one[- ]on[- ]one)\b/i,
  },
];

export const RawEditor = forwardRef<
  NoteEditorRef,
  {
    sessionId: string;
    rawMd: string;
    sessionTitle: string;
    className?: string;
    onNavigateToTitle?: (pixelWidth?: number) => void;
    syncTasks?: boolean;
    showFormatToolbar?: boolean;
    onViewReady?: (view: EditorView) => void;
    onViewDisposed?: (view: EditorView) => void;
  }
>(
  (
    {
      sessionId,
      rawMd,
      sessionTitle,
      className,
      onNavigateToTitle,
      syncTasks = true,
      showFormatToolbar = true,
      onViewReady,
      onViewDisposed,
    },
    ref,
  ) => {
    const { t } = useLingui();
    const updateSession = useUpdateSession(sessionId);
    const { audioExists, audioExistsResolved } = useAudioPlayer();
    const canShowTranscript = useCanShowTranscript(sessionId, { audioExists });
    const hasCaptures = useMeetingCaptures(sessionId).length > 0;
    const resolveAttachment = useAttachmentResolver(sessionId);
    const { audioDropTargetProps, fileHandlerConfig, isAudioDragActive } =
      useNoteFileHandlerConfig(sessionId);
    const initialContent = useMemo<JSONContent>(
      () => removeDocumentTitle(parseJsonContent(rawMd), sessionTitle),
      [rawMd, sessionTitle],
    );
    const persistedIsMemoEmpty = useMemo(
      () => isPristineNoteDoc(initialContent),
      [initialContent],
    );
    const [liveMemoState, setLiveMemoState] = useState(() => ({
      sessionId,
      isEmpty: persistedIsMemoEmpty,
    }));
    const isMemoEmpty =
      liveMemoState.sessionId === sessionId
        ? liveMemoState.isEmpty
        : persistedIsMemoEmpty;
    const editorRef = useRef<NoteEditorRef>(null);
    const setEditorRef = useCallback(
      (editor: NoteEditorRef | null) => {
        editorRef.current = editor;
        if (typeof ref === "function") {
          ref(editor);
        } else if (ref) {
          ref.current = editor;
        }
      },
      [ref],
    );

    const persistChange = useCallback(
      (
        input: JSONContent,
        templateId?: string,
        templateSnapshot?: AppliedTemplateSnapshot,
      ) => {
        const portableInput = normalizePortableAttachmentUrls(input);
        return updateSession({
          raw_md: JSON.stringify(portableInput),
          ...(templateId ? { raw_template_id: templateId } : {}),
          ...(templateSnapshot
            ? { raw_template_snapshot: templateSnapshot }
            : {}),
        });
      },
      [updateSession],
    );

    const pendingTemplateIdRef = useRef<string | undefined>(undefined);
    const pendingTemplateSnapshotRef = useRef<
      AppliedTemplateSnapshot | undefined
    >(undefined);
    const handleChange = useCallback(
      (input: JSONContent) => {
        const templateId = pendingTemplateIdRef.current;
        const templateSnapshot = pendingTemplateSnapshotRef.current;
        pendingTemplateIdRef.current = undefined;
        pendingTemplateSnapshotRef.current = undefined;
        void persistChange(input, templateId, templateSnapshot).catch(
          (error) => {
            console.error("[raw-editor] failed to persist note", error);
          },
        );
      },
      [persistChange],
    );

    const handleDocumentChange = useCallback(
      (input: JSONContent) => {
        const isEmpty = isPristineNoteDoc(input);
        setLiveMemoState((current) => {
          if (current.sessionId === sessionId && current.isEmpty === isEmpty) {
            return current;
          }
          return { sessionId, isEmpty };
        });
      },
      [sessionId],
    );

    const getMemoBriefEditor = useCallback(() => {
      const editor = editorRef.current;
      if (!editor) {
        return null;
      }
      return {
        replaceContent: (content: JSONContent) => {
          editor.commands.replaceContent(content);
        },
        flushPendingChanges: () => {
          editor.flushPendingChanges();
        },
      };
    }, []);
    const sessionMode = useListener((state) => state.getSessionMode(sessionId));
    const {
      visible: briefVisible,
      isGenerating,
      createBrief,
    } = useCreatePreMeetingBrief({
      sessionId,
      sessionMode,
      isMemoView: true,
      isMemoEmpty,
      onSwitchToMemos: noop,
      getMemoEditor: getMemoBriefEditor,
    });

    const handleApplyTemplate = useCallback((template: UserTemplate) => {
      const content = template.sections.flatMap((section) => {
        const title = section.title.trim();
        if (!title) {
          return [];
        }

        return [
          {
            type: "heading",
            attrs: { level: 2 },
            content: [{ type: "text", text: title }],
          },
          { type: "paragraph" },
        ];
      });
      if (content.length === 0) {
        return;
      }

      const editor = editorRef.current;
      if (!editor) return;

      const nextContent = { type: "doc", content };
      pendingTemplateIdRef.current = template.id;
      pendingTemplateSnapshotRef.current = {
        templateId: template.id,
        sections: template.sections.flatMap((section) => {
          const title = section.title.trim();
          return title ? [title] : [];
        }),
      };
      editor.commands.replaceContent(nextContent);
      editor.flushPendingChanges();
    }, []);

    const mentionConfig = useMentionConfig();
    const hashtagConfig = useHashtagConfig(sessionId);
    // Stable identity: NoteEditor keys whole-document memos off this.
    const taskSource = useMemo(
      () =>
        syncTasks
          ? ({ type: "session_raw_note", id: sessionId } as const)
          : undefined,
      [syncTasks, sessionId],
    );
    const placeholderComponent = useMemo(
      () => () => (isGenerating ? t`Creating brief...` : t`Start writing...`),
      [isGenerating, t],
    );
    return (
      <AudioDropTarget
        targetProps={audioDropTargetProps}
        isActive={isAudioDragActive}
      >
        <>
          <div className="relative min-h-full">
            <NoteEditor
              ref={setEditorRef}
              className={cn(["session-note-editor", className])}
              key={`session-${sessionId}-raw`}
              initialContent={initialContent}
              resolveAttachment={resolveAttachment}
              handleChange={handleChange}
              onDocumentChange={handleDocumentChange}
              placeholderComponent={placeholderComponent}
              readOnly={isGenerating}
              scrollBottomInset={80}
              mentionConfig={mentionConfig}
              hashtagConfig={hashtagConfig}
              sessionMentionDropConfig={sessionMentionDropConfig}
              onNavigateToTitle={onNavigateToTitle}
              onLinkOpen={openEditorLink}
              fileHandlerConfig={fileHandlerConfig}
              taskSource={taskSource}
              extraNodeViews={extraNodeViews}
              showFormatToolbar={showFormatToolbar}
              enforceTitleHeading={false}
              onViewReady={onViewReady}
              onViewDisposed={onViewDisposed}
            />
            {isMemoEmpty && !isGenerating && !hasCaptures ? (
              <div className="pointer-events-none absolute inset-x-0 top-8 z-10 flex flex-col">
                {briefVisible && audioExistsResolved && !canShowTranscript ? (
                  <CreateBriefSuggestion onCreate={createBrief} />
                ) : null}
                {audioExistsResolved && !canShowTranscript ? (
                  <TemplateEmptyState
                    sessionId={sessionId}
                    title={sessionTitle}
                    onApply={handleApplyTemplate}
                  />
                ) : null}
              </div>
            ) : null}
          </div>
          <MeetingScreenVideoPlayer sessionId={sessionId} />
          <MeetingScreenGallery sessionId={sessionId} />
          <MeetingCaptures sessionId={sessionId} />
          <MeetingChatHighlights sessionId={sessionId} />
        </>
      </AudioDropTarget>
    );
  },
);

function getFavoriteTemplates(templates: UserTemplate[]) {
  return [...templates]
    .filter(
      (template) =>
        template.pinned &&
        template.sections.some((section) => section.title.trim()),
    )
    .sort((a, b) => {
      const orderA = a.pinOrder ?? Infinity;
      const orderB = b.pinOrder ?? Infinity;
      if (orderA !== orderB) {
        return orderA - orderB;
      }
      return (a.title || "").localeCompare(b.title || "");
    });
}

function getSuggestedTemplates(
  templates: UserTemplate[],
  favoriteTemplates: UserTemplate[],
  {
    title,
    participantCount,
  }: {
    title: string;
    participantCount: number;
  },
) {
  const favoriteIds = new Set(favoriteTemplates.map((template) => template.id));
  const availableTemplates = templates.filter(
    (template) =>
      !favoriteIds.has(template.id) &&
      template.sections.some((section) => section.title.trim()),
  );
  const contextualIds = contextualTemplateRules
    .filter((rule) => rule.pattern.test(title))
    .map((rule) => rule.id);
  if (participantCount === 2) {
    contextualIds.push("default-one-on-one-meeting");
  }
  const preferredTemplateIds = [
    ...new Set([...contextualIds, ...defaultSuggestedTemplateIds]),
  ];
  const preferredTemplates = preferredTemplateIds.flatMap((id) => {
    const template = availableTemplates.find(
      (candidate) => candidate.id === id,
    );
    return template ? [template] : [];
  });
  const preferredIds = new Set(
    preferredTemplates.map((template) => template.id),
  );
  const fallbackTemplates = availableTemplates
    .filter((template) => !preferredIds.has(template.id))
    .sort((a, b) => (a.title || "").localeCompare(b.title || ""));

  return [...preferredTemplates, ...fallbackTemplates].slice(
    0,
    defaultSuggestedTemplateIds.length,
  );
}

function TemplateEmptyState({
  sessionId,
  title,
  onApply,
}: {
  sessionId: string;
  title: string;
  onApply: (template: UserTemplate) => void;
}) {
  const { t } = useLingui();
  const userTemplates = useUserTemplates();
  const participantCount = useSessionParticipants(sessionId).filter(
    (participant) => participant.source !== "excluded",
  ).length;
  const createTemplate = useCreateTemplate();
  const openTemplatesTab = useOpenTemplatesTab();
  const favoriteTemplates = useMemo(
    () => getFavoriteTemplates(userTemplates),
    [userTemplates],
  );
  const suggestedTemplates = useMemo(
    () =>
      getSuggestedTemplates(userTemplates, favoriteTemplates, {
        title,
        participantCount,
      }),
    [favoriteTemplates, participantCount, title, userTemplates],
  );
  const handleCreateTemplate = useCallback(() => {
    void (async () => {
      const templateId = await createTemplate({
        title: t`New Template`,
        description: "",
        sections: [],
      });
      if (!templateId) {
        return;
      }

      openTemplatesTab({
        selectedMineId: templateId,
        showHomepage: false,
      });
    })();
  }, [createTemplate, openTemplatesTab, t]);

  return (
    <>
      <TemplateSection
        label={t`Start with a favorite template`}
        templates={favoriteTemplates}
        onApply={onApply}
      />
      <TemplateSection
        label={t`Suggested templates`}
        templates={suggestedTemplates}
        onApply={onApply}
      />
      <button
        type="button"
        onClick={handleCreateTemplate}
        className={cn([
          "hover:bg-accent focus-visible:bg-accent pointer-events-auto -ml-2 flex h-8 w-fit max-w-full items-center gap-2 rounded-md px-2 text-left",
          "text-muted-foreground hover:text-foreground focus-visible:text-foreground transition-colors focus-visible:outline-hidden",
        ])}
      >
        <Plus aria-hidden className="size-4" />
        <span className="text-sm font-medium">{t`New template`}</span>
      </button>
    </>
  );
}

function TemplateSection({
  label,
  templates,
  onApply,
}: {
  label: string;
  templates: UserTemplate[];
  onApply: (template: UserTemplate) => void;
}) {
  const { t } = useLingui();
  if (templates.length === 0) {
    return null;
  }

  return (
    <>
      <p className="text-muted-foreground flex h-8 items-center text-xs">
        {label}
      </p>
      {templates.map((template) => (
        <button
          key={template.id}
          type="button"
          onClick={() => onApply(template)}
          className={cn([
            "hover:bg-accent focus-visible:bg-accent pointer-events-auto -ml-2 flex h-8 w-fit max-w-full items-center gap-2 rounded-md px-2 text-left",
            "text-muted-foreground hover:text-foreground focus-visible:text-foreground transition-colors focus-visible:outline-hidden",
          ])}
        >
          <TemplateIconGlyph icon={template.icon} className="size-4 text-sm" />
          <span className="min-w-0 truncate text-sm font-medium">
            {template.title || t`Untitled`}
          </span>
        </button>
      ))}
    </>
  );
}
