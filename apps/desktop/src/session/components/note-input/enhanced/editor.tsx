import type { EditorView } from "prosemirror-view";
import {
  forwardRef,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
} from "react";

import { parseJsonContent } from "@anlg/editor/markdown";
import {
  NoteEditor,
  type JSONContent,
  type NoteEditorRef,
  normalizePortableAttachmentUrls,
} from "@anlg/editor/note";
import { setChangeHighlights } from "@anlg/editor/plugins";

import { AudioDropTarget } from "../audio-drop-target";
import { useNoteFileHandlerConfig } from "../file-handler";

import { AppLinkView } from "~/editor-bridge/app-link-view";
import { useHashtagConfig } from "~/editor-bridge/hashtag-config";
import { useMentionConfig } from "~/editor-bridge/mention-config";
import { openEditorLink } from "~/editor-bridge/open-editor-link";
import { sessionMentionDropConfig } from "~/editor-bridge/session-mention-drop";
import { SessionNodeView } from "~/editor-bridge/session-view";
import {
  SourceRefSessionContext,
  SourceRefView,
} from "~/editor-bridge/source-ref-view";
import { hasStoredNoteContent } from "~/session/components/shared";
import { useAttachmentResolver } from "~/session/hooks/useAttachmentResolver";
import { useUpdateEnhancedNoteContent } from "~/session/queries";
import {
  ensureFirstLineTitle,
  extractFirstLineTitle,
  documentTitlePlaceholder,
} from "~/session/title-content";

const extraNodeViews = {
  appLink: AppLinkView,
  session: SessionNodeView,
  sourceRef: SourceRefView,
};

function isCanonicalEmptyDocument(
  content: JSONContent,
  sessionTitle: string,
): boolean {
  const [title, body, ...rest] = content.content ?? [];
  const expectedTitle = sessionTitle.trim();
  const titleContent = title?.content ?? [];
  const titleAttrs = title?.attrs ?? {};
  const bodyAttrs = body?.attrs ?? {};
  const hasExpectedTitle = expectedTitle
    ? titleContent.length === 1 &&
      titleContent[0]?.type === "text" &&
      titleContent[0].text === expectedTitle &&
      !titleContent[0].marks?.length
    : titleContent.length === 0;
  return (
    content.type === "doc" &&
    rest.length === 0 &&
    title?.type === "heading" &&
    titleAttrs.level === 1 &&
    Object.keys(titleAttrs).length === 1 &&
    hasExpectedTitle &&
    body?.type === "paragraph" &&
    Object.keys(bodyAttrs).length === 0 &&
    !body.content?.length
  );
}

const EnhancedEditorInner = forwardRef<
  NoteEditorRef,
  {
    sessionId: string;
    sessionTitle: string;
    enhancedNoteId: string;
    content: string;
    contentOverride?: JSONContent;
    change?: { before: JSONContent; after: JSONContent } | null;
    onNavigateToTitle?: (pixelWidth?: number) => void;
    onViewReady?: (view: EditorView) => void;
    onViewDisposed?: (view: EditorView) => void;
  }
>(
  (
    {
      sessionId,
      sessionTitle,
      enhancedNoteId,
      content,
      contentOverride,
      change = null,
      onNavigateToTitle,
      onViewReady,
      onViewDisposed,
    },
    ref,
  ) => {
    const { audioDropTargetProps, fileHandlerConfig, isAudioDragActive } =
      useNoteFileHandlerConfig(sessionId);
    const resolveAttachment = useAttachmentResolver(sessionId);
    const updateContent = useUpdateEnhancedNoteContent(
      enhancedNoteId,
      sessionId,
    );

    const initialContent = useMemo<JSONContent>(
      () =>
        ensureFirstLineTitle(
          contentOverride ?? parseJsonContent(content),
          sessionTitle,
        ),
      [content, contentOverride, sessionTitle],
    );
    const persistChanges = contentOverride === undefined;
    const editorKey = persistChanges
      ? `enhanced-note-${enhancedNoteId}`
      : `enhanced-note-${enhancedNoteId}-preview`;

    const handleChange = useCallback(
      (input: JSONContent) => {
        const portableInput = normalizePortableAttachmentUrls(input);
        if (
          content === "" &&
          isCanonicalEmptyDocument(portableInput, sessionTitle)
        ) {
          return;
        }
        const title = extractFirstLineTitle(portableInput);
        const nextTitle =
          title !== null || hasStoredNoteContent(content)
            ? (title ?? "")
            : undefined;
        void updateContent(JSON.stringify(portableInput), nextTitle).catch(
          (error) => {
            console.error("[enhanced-editor] failed to persist summary", error);
          },
        );
      },
      [content, sessionTitle, updateContent],
    );

    const viewRef = useRef<EditorView | null>(null);
    const changeRef = useRef(change);
    changeRef.current = change;
    const handleViewReady = useCallback(
      (view: EditorView) => {
        viewRef.current = view;
        setChangeHighlights(view, changeRef.current);
        onViewReady?.(view);
      },
      [onViewReady],
    );
    const handleViewDisposed = useCallback(
      (view: EditorView) => {
        if (viewRef.current === view) viewRef.current = null;
        onViewDisposed?.(view);
      },
      [onViewDisposed],
    );
    // Runs after the editor took in the new content.
    useEffect(() => {
      if (viewRef.current) setChangeHighlights(viewRef.current, change);
    }, [change, initialContent]);

    const mentionConfig = useMentionConfig();
    const hashtagConfig = useHashtagConfig(sessionId);
    // Stable identity: NoteEditor keys whole-document memos off this.
    const taskSource = useMemo(
      () =>
        persistChanges
          ? ({ type: "enhanced_note", id: enhancedNoteId } as const)
          : undefined,
      [persistChanges, enhancedNoteId],
    );

    return (
      <AudioDropTarget
        targetProps={audioDropTargetProps}
        isActive={isAudioDragActive}
      >
        <div className="relative min-h-full">
          <SourceRefSessionContext.Provider value={sessionId}>
            <NoteEditor
              ref={ref}
              className="session-note-editor enhanced-summary-editor"
              key={editorKey}
              initialContent={initialContent}
              scrollBottomInset={80}
              resolveAttachment={resolveAttachment}
              handleChange={persistChanges ? handleChange : undefined}
              placeholderComponent={documentTitlePlaceholder}
              mentionConfig={mentionConfig}
              hashtagConfig={hashtagConfig}
              sessionMentionDropConfig={sessionMentionDropConfig}
              onNavigateToTitle={onNavigateToTitle}
              onLinkOpen={openEditorLink}
              fileHandlerConfig={fileHandlerConfig}
              taskSource={taskSource}
              extraNodeViews={extraNodeViews}
              onViewReady={handleViewReady}
              onViewDisposed={handleViewDisposed}
              syncContentWhenFocused={!persistChanges}
            />
          </SourceRefSessionContext.Provider>
        </div>
      </AudioDropTarget>
    );
  },
);

export const EnhancedEditor = memo(EnhancedEditorInner);
