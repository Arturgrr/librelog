import { useLingui } from "@lingui/react/macro";
import { save } from "@tauri-apps/plugin-dialog";
import { useCallback, useMemo, useRef, useState } from "react";
import { Streamdown } from "streamdown";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import {
  ArrowCounterClockwise,
  Brain,
  Check,
  CircleNotch,
  Copy,
  DownloadSimple,
  GitBranch,
  SpeakerHigh,
  SpeakerX,
} from "@anlg/ui/components/icons";
import { streamdownIcons } from "@anlg/ui/components/streamdown-icons";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import {
  Disclosure,
  FlatDisclosureGroup,
  MessageBubble,
  MessageContainer,
  useFlatDisclosure,
} from "./shared";
import { MessageTimestamp } from "./timestamp";
import { Tool } from "./tool";
import type { Part } from "./types";

import { MCP_TOOL_PREFIX } from "~/chat/mcp/servers";
import { hasRenderableContent } from "~/chat/message-content";
import type { AnlgUIMessage } from "~/chat/types";
import {
  CitationChip,
  MeetingCitationPreview,
} from "~/session/citations/citation-chip";
import {
  type ChatCitation,
  citationLabelFromHref,
  linkChatCitations,
  stripChatCitations,
} from "~/session/citations/markers";
import { openCitedSource } from "~/session/citations/open";

function getMessageText(message: AnlgUIMessage): string {
  return message.parts
    .filter(
      (part): part is Extract<Part, { type: "text" }> => part.type === "text",
    )
    .map((part) =>
      message.role === "user" ? part.text : stripChatCitations(part.text),
    )
    .join("\n");
}

/** A file name from the answer's first line, as `answer-title.md`. */
export function answerFileName(text: string): string {
  const firstLine =
    text
      .split("\n")
      .map((line) => line.replace(/^[#>*\-\s]+/, "").trim())
      .find(Boolean) ?? "";
  const slug = firstLine
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 60)
    .replace(/-+$/, "");
  return `${slug || "answer"}.md`;
}

/**
 * Reads an answer aloud with the system's own voices (the Web Speech API),
 * so nothing leaves the computer. Where the WebView has no voices (Linux's
 * WebKitGTK) the button is not shown.
 */
function useReadAloud(text: () => string) {
  const [speaking, setSpeakingState] = useState(false);
  // The unmount cleanup reads the latest state, not the first render's.
  const speakingRef = useRef(false);
  const setSpeaking = (value: boolean) => {
    speakingRef.current = value;
    setSpeakingState(value);
  };
  const available =
    typeof window !== "undefined" && "speechSynthesis" in window;
  useMountEffect(() => () => {
    if (speakingRef.current) window.speechSynthesis.cancel();
  });
  const toggle = () => {
    const synth = window.speechSynthesis;
    synth.cancel();
    if (speaking) {
      setSpeaking(false);
      return;
    }
    const utterance = new SpeechSynthesisUtterance(text());
    utterance.onend = () => setSpeaking(false);
    utterance.onerror = () => setSpeaking(false);
    synth.speak(utterance);
    setSpeaking(true);
  };
  return { available, speaking, toggle };
}

async function exportAnswer(text: string) {
  const path = await save({
    defaultPath: answerFileName(text),
    filters: [{ name: "Markdown", extensions: ["md"] }],
  });
  if (!path) return;
  const result = await fs2Commands.writeTextFile(path, `${text.trim()}\n`);
  if (result.status === "error") throw new Error(result.error);
}

export function NormalMessage({
  message,
  handleReload,
  onBranch,
}: {
  message: AnlgUIMessage;
  handleReload?: () => void;
  onBranch?: () => void;
}) {
  const { t } = useLingui();
  const isUser = message.role === "user";
  const activityParts = isUser ? [] : message.parts.filter(isActivityPart);
  const activityRunning = activityParts.some((part) =>
    part.type === "reasoning"
      ? part.state === "streaming"
      : "state" in part &&
        (part.state === "input-streaming" || part.state === "input-available"),
  );
  const visibleParts = isUser
    ? message.parts
    : message.parts.filter((part) => !isActivityPart(part));
  const [copied, setCopied] = useState(false);
  const readAloud = useReadAloud(() =>
    getMessageText(message).replace(/[#*_`>|]/g, ""),
  );
  const copiedResetTimeoutRef = useRef<number | null>(null);

  useMountEffect(() => {
    return () => {
      if (copiedResetTimeoutRef.current !== null) {
        window.clearTimeout(copiedResetTimeoutRef.current);
      }
    };
  });

  const handleCopy = useCallback(async () => {
    const text = getMessageText(message);
    try {
      await navigator.clipboard.writeText(text);
      if (copiedResetTimeoutRef.current !== null) {
        window.clearTimeout(copiedResetTimeoutRef.current);
      }
      setCopied(true);
      copiedResetTimeoutRef.current = window.setTimeout(() => {
        setCopied(false);
        copiedResetTimeoutRef.current = null;
      }, 2000);
    } catch {
      // ignore
    }
  }, [message]);

  if (!hasRenderableContent(message)) {
    return null;
  }

  return (
    <MessageContainer align={isUser ? "end" : "start"}>
      <div
        className={cn([
          "group/message flex min-w-0 flex-col",
          isUser ? "max-w-[85%] items-end" : "w-full",
        ])}
      >
        <MessageBubble variant={isUser ? "user" : "assistant"}>
          {activityParts.length > 0 && (
            <Disclosure
              icon={
                activityRunning ? (
                  <CircleNotch className="h-3 w-3 animate-spin" />
                ) : (
                  <Brain className="h-3 w-3" />
                )
              }
              title={t`Activity`}
            >
              <FlatDisclosureGroup>
                {activityParts.map((part, i) => (
                  <Part key={i} part={part as Part} />
                ))}
              </FlatDisclosureGroup>
            </Disclosure>
          )}
          {visibleParts.map((part, i) => (
            <Part key={i} part={part as Part} />
          ))}
        </MessageBubble>
        <div className="mt-1 flex min-h-6 items-center gap-1 opacity-0 transition-opacity group-focus-within/message:opacity-100 group-hover/message:opacity-100">
          {!isUser && (
            <>
              <button
                onClick={handleCopy}
                className={`p-1 transition-colors ${copied ? "text-foreground" : "text-muted-foreground hover:text-foreground"}`}
                aria-label={t`Copy message`}
              >
                {copied ? <Check size={14} /> : <Copy size={14} />}
              </button>
              <button
                onClick={() =>
                  void exportAnswer(getMessageText(message)).catch((error) =>
                    console.error("[chat] export failed", error),
                  )
                }
                className="text-muted-foreground hover:text-foreground p-1 transition-colors"
                aria-label={t`Save answer as Markdown`}
                title={t`Save answer as Markdown`}
              >
                <DownloadSimple size={14} />
              </button>
              {readAloud.available && (
                <button
                  onClick={readAloud.toggle}
                  className="text-muted-foreground hover:text-foreground p-1 transition-colors"
                  aria-label={
                    readAloud.speaking ? t`Stop reading` : t`Read aloud`
                  }
                  title={readAloud.speaking ? t`Stop reading` : t`Read aloud`}
                >
                  {readAloud.speaking ? (
                    <SpeakerX size={14} />
                  ) : (
                    <SpeakerHigh size={14} />
                  )}
                </button>
              )}
              {onBranch && (
                <button
                  onClick={onBranch}
                  className="text-muted-foreground hover:text-foreground p-1 transition-colors"
                  aria-label={t`Branch from here`}
                  title={t`Continue in a new chat from this answer`}
                >
                  <GitBranch size={14} />
                </button>
              )}
              {handleReload && (
                <button
                  onClick={handleReload}
                  className="text-muted-foreground hover:text-foreground p-1 transition-colors"
                  aria-label={t`Regenerate message`}
                >
                  <ArrowCounterClockwise size={14} />
                </button>
              )}
            </>
          )}
          <MessageTimestamp createdAt={message.metadata?.createdAt} />
        </div>
      </div>
    </MessageContainer>
  );
}

function isActivityPart(part: AnlgUIMessage["parts"][number]) {
  if (part.type === "reasoning") {
    return part.text.trim().length > 0;
  }

  return (
    (part.type.startsWith("tool-") || part.type === "dynamic-tool") &&
    part.type !== "tool-edit_memo" &&
    part.type !== "tool-edit_summary" &&
    part.type !== "tool-update_prompt_template" &&
    // Kept out of the folded activity so a call waiting for consent shows.
    !part.type.startsWith(`tool-${MCP_TOOL_PREFIX}`)
  );
}

function Part({ part }: { part: Part }) {
  if (part.type === "reasoning") {
    return <Reasoning part={part} />;
  }
  if (part.type === "text") {
    return <Text part={part} />;
  }
  if (part.type === "step-start") {
    return null;
  }

  return <Tool part={part} />;
}

function Reasoning({ part }: { part: Extract<Part, { type: "reasoning" }> }) {
  const flat = useFlatDisclosure();
  const raw = part.text.trim();

  if (!raw) {
    return null;
  }

  const cleaned = raw
    .replace(/[\n`*#"]/g, " ")
    .replace(/\s+/g, " ")
    .trim();

  const streaming = part.state !== "done";
  const title = streaming ? cleaned.slice(-150) : cleaned;

  if (!title) {
    return null;
  }

  if (flat) {
    return (
      <div className="my-1.5 flex items-start gap-2 first:mt-0 last:mb-0">
        {streaming ? (
          <CircleNotch className="mt-0.5 h-3 w-3 shrink-0 animate-spin" />
        ) : (
          <Brain className="text-muted-foreground mt-0.5 h-3 w-3 shrink-0" />
        )}
        <div className="text-muted-foreground min-w-0 flex-1 text-xs whitespace-pre-wrap">
          {part.text}
        </div>
      </div>
    );
  }

  return (
    <Disclosure
      icon={<Brain className="h-3 w-3" />}
      title={title}
      disabled={streaming}
    >
      <div className="text-muted-foreground text-sm whitespace-pre-wrap">
        {part.text}
      </div>
    </Disclosure>
  );
}

const chatComponents = {
  h1: (props: React.HTMLAttributes<HTMLHeadingElement>) => {
    return (
      <h1 className="mt-3 mb-1 text-base font-semibold first:mt-0">
        {props.children as React.ReactNode}
      </h1>
    );
  },
  h2: (props: React.HTMLAttributes<HTMLHeadingElement>) => {
    return (
      <h2 className="mt-3 mb-1 text-base font-semibold first:mt-0">
        {props.children as React.ReactNode}
      </h2>
    );
  },
  h3: (props: React.HTMLAttributes<HTMLHeadingElement>) => {
    return (
      <h3 className="mt-2 mb-1 text-sm font-semibold first:mt-0">
        {props.children as React.ReactNode}
      </h3>
    );
  },
  ul: (props: React.HTMLAttributes<HTMLUListElement>) => {
    return (
      <ul className="overflow-wrap-anywhere mb-1 list-disc pl-5">
        {props.children as React.ReactNode}
      </ul>
    );
  },
  ol: (props: React.HTMLAttributes<HTMLOListElement>) => {
    return (
      <ol className="overflow-wrap-anywhere mb-1 list-decimal pl-5">
        {props.children as React.ReactNode}
      </ol>
    );
  },
  li: (props: React.HTMLAttributes<HTMLLIElement>) => {
    return (
      <li className="overflow-wrap-anywhere mb-1 min-w-0">
        {props.children as React.ReactNode}
      </li>
    );
  },
  p: (props: React.HTMLAttributes<HTMLParagraphElement>) => {
    return (
      <p className="mb-1.5 last:mb-0">{props.children as React.ReactNode}</p>
    );
  },
} as const;

function ChatCitationChip({ citation }: { citation: ChatCitation }) {
  const { t } = useLingui();
  const label = citation.label;

  return (
    <CitationChip
      label={label}
      ariaLabel={t`Open source ${label}`}
      preview={
        <MeetingCitationPreview
          sessionId={citation.sessionId}
          ms={citation.ms}
        />
      }
      onOpen={() => openCitedSource(citation.sessionId, { ms: citation.ms })}
    />
  );
}

function Text({ part }: { part: Extract<Part, { type: "text" }> }) {
  const isAnimating = part.state !== "done";
  const { markdown, citations } = useMemo(
    () => linkChatCitations(part.text),
    [part.text],
  );
  const components = useMemo(
    () =>
      citations.length === 0
        ? chatComponents
        : {
            ...chatComponents,
            a: ({
              node: _node,
              className,
              ...props
            }: React.AnchorHTMLAttributes<HTMLAnchorElement> & {
              node?: unknown;
            }) => {
              const label = citationLabelFromHref(props.href);
              const citation = citations.find(
                (candidate) => candidate.label === label,
              );
              if (citation) {
                return <ChatCitationChip citation={citation} />;
              }
              return (
                <a
                  {...props}
                  data-streamdown="link"
                  rel="noreferrer"
                  target="_blank"
                  className={cn([
                    "text-primary font-medium wrap-anywhere underline",
                    className,
                  ])}
                />
              );
            },
          },
    [citations],
  );

  return (
    <Streamdown
      icons={streamdownIcons}
      components={components}
      className="overflow-wrap-anywhere min-w-0 px-0.5 py-1"
      caret="block"
      isAnimating={isAnimating}
      linkSafety={{ enabled: false }}
    >
      {markdown}
    </Streamdown>
  );
}
