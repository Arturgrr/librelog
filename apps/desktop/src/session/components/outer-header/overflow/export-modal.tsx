import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { downloadDir, join } from "@tauri-apps/api/path";
import { save } from "@tauri-apps/plugin-dialog";
import { useMemo, useState } from "react";

import { json2md } from "@anlg/editor/markdown";
import {
  commands as exportCommands,
  type ExportMetadata,
  type TranscriptItem,
} from "@anlg/plugin-export";
import { commands as fs2Commands } from "@anlg/plugin-fs2";
import { commands as localApiCommands } from "@anlg/plugin-local-api";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { cn } from "@anlg/utils";

import { formatDate, formatDuration } from "./export-utils";
import { renderSubtitles } from "./subtitles";

import { useTranscriptExportSegments } from "~/session/components/note-input/transcript/export-data";
import {
  useEnhancedNote,
  useSession,
  useSessionParticipants,
} from "~/session/queries";
import {
  getStoredSettingValues,
  useSetSettingValues,
  useStoredSettingValuesQuery,
} from "~/settings/queries";
import { isAppStoreBuild } from "~/shared/app-store";
import type { EditorView } from "~/store/zustand/tabs/schema";
import { useSessionTranscriptMetadata } from "~/stt/queries";

const FILE_FORMATS = ["pdf", "docx", "txt", "md", "org", "srt", "vtt"] as const;

type FileFormat = (typeof FILE_FORMATS)[number];

const isSubtitleFormat = (format: FileFormat): format is "srt" | "vtt" =>
  format === "srt" || format === "vtt";

function parseExportFormat(value: string | undefined): FileFormat {
  return FILE_FORMATS.find((format) => format === value) ?? "pdf";
}

// Structured fields for Obsidian and scripts; an export without them still
// beats a failed export.
async function markdownFrontmatter(sessionId: string): Promise<string> {
  try {
    const result = await localApiCommands.meetingMarkdownFrontmatter(sessionId);
    return result.status === "ok" ? result.data : "";
  } catch {
    return "";
  }
}

function markdownToText(content: string): string {
  return content
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/\[([^\]]+)\]\(([^)]+)\)/g, "$1 ($2)")
    .replace(/^\s*[-*+]\s+/gm, "• ")
    .replace(/^\s*\d+\.\s+/gm, "")
    .replace(/\*\*(.*?)\*\*/g, "$1")
    .replace(/\*(.*?)\*/g, "$1")
    .replace(/__(.*?)__/g, "$1")
    .replace(/_(.*?)_/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function markdownToOrg(content: string): string {
  return content
    .replace(/^(#{1,6})\s+/gm, (_match, hashes: string) => {
      return `${"*".repeat(hashes.length)} `;
    })
    .replace(/\[([^\]]+)\]\(([^)]+)\)/g, "[[$2][$1]]")
    .replace(/\*\*(.*?)\*\*/g, "*$1*")
    .replace(/__(.*?)__/g, "*$1*")
    .replace(/`([^`]+)`/g, "~$1~")
    .trim();
}

type ExportModalProps = {
  sessionId: string;
  currentView: EditorView;
  open: boolean;
  onOpenChange: (open: boolean) => void;
};

type ExportConfig = {
  format: FileFormat;
  includeMemo: boolean;
  includeSummary: boolean;
  includeTranscript: boolean;
};

function readExportConfig(values: {
  export_format?: string;
  export_include_memo?: boolean;
  export_include_summary?: boolean;
  export_include_transcript?: boolean;
}): ExportConfig {
  return {
    format: parseExportFormat(values.export_format),
    includeMemo: values.export_include_memo ?? false,
    includeSummary: values.export_include_summary ?? true,
    includeTranscript: values.export_include_transcript ?? false,
  };
}

export function ExportModal(props: ExportModalProps) {
  const settingsQuery = useStoredSettingValuesQuery();
  if (settingsQuery.isLoading) {
    return null;
  }
  // Read here, not in the content: a fresh live-query handle reports empty
  // on its first render, so the content must receive settled values as props
  // or its draft state freezes the empty first read.
  return (
    <ExportModalContent
      initialConfig={readExportConfig(settingsQuery.data?.values ?? {})}
      {...props}
    />
  );
}

function ExportModalContent({
  sessionId,
  currentView,
  open,
  onOpenChange,
  initialConfig,
}: ExportModalProps & { initialConfig: ExportConfig }) {
  const { i18n, t } = useLingui();
  const persistExportConfig = useSetSettingValues();
  const [format, setFormat] = useState<FileFormat>(initialConfig.format);
  const [includeMemo, setIncludeMemo] = useState(initialConfig.includeMemo);
  const [includeSummary, setIncludeSummary] = useState(
    initialConfig.includeSummary,
  );
  const [includeTranscript, setIncludeTranscript] = useState(
    initialConfig.includeTranscript,
  );
  const [includeSpeakers, setIncludeSpeakers] = useState(true);

  const session = useSession(sessionId);
  const sessionTitle = session?.title;
  const sessionCreatedAt = session?.created_at;
  const rawMd = session?.raw_md;

  const enhancedNoteId = currentView.type === "enhanced" ? currentView.id : "";
  const summaryContent = useEnhancedNote(enhancedNoteId)?.content;
  const participants = useSessionParticipants(sessionId);

  const participantNames = useMemo(
    () => participants.map((participant) => participant.name).filter(Boolean),
    [participants],
  );

  const { data: transcriptItems, isLoading: isTranscriptLoading } =
    useTranscriptExportSegments(sessionId);

  const transcripts = useSessionTranscriptMetadata(sessionId);

  const transcriptDuration = useMemo((): string | null => {
    if (transcripts.length === 0) {
      return null;
    }

    let minStartedAt: number | null = null;
    let maxEndedAt: number | null = null;

    for (const transcript of transcripts) {
      if (minStartedAt === null || transcript.startedAt < minStartedAt) {
        minStartedAt = transcript.startedAt;
      }
      if (transcript.endedAt !== undefined) {
        if (maxEndedAt === null || transcript.endedAt > maxEndedAt) {
          maxEndedAt = transcript.endedAt;
        }
      }
    }

    if (minStartedAt !== null && maxEndedAt !== null) {
      return formatDuration(minStartedAt, maxEndedAt);
    }
    return null;
  }, [transcripts]);

  const getMemoMd = (): string => {
    if (!rawMd) return "";
    try {
      const parsed = JSON.parse(rawMd);
      return json2md(parsed);
    } catch {
      return "";
    }
  };

  const getSummaryMd = (): string => {
    if (!summaryContent) return "";
    try {
      const parsed = JSON.parse(summaryContent);
      return json2md(parsed);
    } catch {
      return "";
    }
  };

  const getTranscriptText = (): string => {
    if (transcriptItems.length === 0) return "";
    return transcriptItems
      .map((item) => {
        const speaker = item.speaker ? `${item.speaker}: ` : "";
        return `${speaker}${item.text}`;
      })
      .join("\n\n");
  };

  const buildMdContent = (config: ExportConfig): string => {
    const { includeMemo, includeSummary, includeTranscript } = config;
    const sections: string[] = [];
    const title = sessionTitle || t`Untitled`;
    sections.push(`# ${title}`);

    if (sessionCreatedAt) {
      sections.push(
        `- ${t`Created`}: ${formatDate(sessionCreatedAt, i18n.locale)}`,
      );
    }

    if (participantNames.length > 0) {
      sections.push(`- ${t`Participants`}: ${participantNames.join(", ")}`);
    }

    if (transcriptDuration) {
      sections.push(`- ${t`Duration`}: ${transcriptDuration}`);
    }

    if (includeMemo) {
      const memo = getMemoMd();
      if (memo) {
        sections.push("");
        sections.push(`## ${t`Memo`}`);
        sections.push(memo);
      }
    }

    if (includeSummary) {
      const summary = getSummaryMd();
      if (summary) {
        sections.push("");
        sections.push(`## ${t`Summary`}`);
        sections.push(summary);
      }
    }

    if (includeTranscript) {
      const transcript = getTranscriptText();
      if (transcript) {
        sections.push("");
        sections.push(`## ${t`Transcript`}`);
        sections.push(transcript);
      }
    }

    return sections.join("\n");
  };

  const buildTxtContent = (config: ExportConfig): string => {
    const { includeMemo, includeSummary, includeTranscript } = config;
    const sections: string[] = [];
    const title = sessionTitle || t`Untitled`;
    sections.push(title);
    sections.push("=".repeat(title.length));

    if (sessionCreatedAt) {
      sections.push(formatDate(sessionCreatedAt, i18n.locale));
    }

    if (participantNames.length > 0) {
      sections.push(`${t`Participants`}: ${participantNames.join(", ")}`);
    }

    if (transcriptDuration) {
      sections.push(`${t`Duration`}: ${transcriptDuration}`);
    }

    if (includeMemo) {
      const memo = getMemoMd();
      if (memo) {
        sections.push("");
        sections.push(t`Memo`);
        sections.push("-".repeat(4));
        sections.push(markdownToText(memo));
      }
    }

    if (includeSummary) {
      const summary = getSummaryMd();
      if (summary) {
        sections.push("");
        sections.push(t`Summary`);
        sections.push("-".repeat(7));
        sections.push(markdownToText(summary));
      }
    }

    if (includeTranscript) {
      const transcript = getTranscriptText();
      if (transcript) {
        sections.push("");
        sections.push(t`Transcript`);
        sections.push("-".repeat(10));
        sections.push(transcript);
      }
    }

    return sections.join("\n");
  };

  const buildOrgContent = (config: ExportConfig): string => {
    const { includeMemo, includeSummary, includeTranscript } = config;
    const sections: string[] = [];
    const title = sessionTitle || t`Untitled`;
    sections.push(`#+TITLE: ${title}`);

    if (sessionCreatedAt) {
      sections.push(`#+DATE: ${formatDate(sessionCreatedAt, i18n.locale)}`);
    }

    sections.push("");
    sections.push(`* ${t`Metadata`}`);

    if (sessionCreatedAt) {
      sections.push(
        `- ${t`Created`} :: ${formatDate(sessionCreatedAt, i18n.locale)}`,
      );
    }

    if (participantNames.length > 0) {
      sections.push(`- ${t`Participants`} :: ${participantNames.join(", ")}`);
    }

    if (transcriptDuration) {
      sections.push(`- ${t`Duration`} :: ${transcriptDuration}`);
    }

    if (includeMemo) {
      const memo = getMemoMd();
      if (memo) {
        sections.push("");
        sections.push(`* ${t`Memo`}`);
        sections.push(markdownToOrg(memo));
      }
    }

    if (includeSummary) {
      const summary = getSummaryMd();
      if (summary) {
        sections.push("");
        sections.push(`* ${t`Summary`}`);
        sections.push(markdownToOrg(summary));
      }
    }

    if (includeTranscript) {
      const transcript = getTranscriptText();
      if (transcript) {
        sections.push("");
        sections.push(`* ${t`Transcript`}`);
        sections.push(transcript);
      }
    }

    return sections.join("\n");
  };

  // PDF and Word are both laid out in Rust from the same structured input.
  const buildDocumentContent = (
    config: ExportConfig,
  ): {
    enhancedMd: string;
    memoMd: string | null;
    transcript: { items: TranscriptItem[] } | null;
    metadata: ExportMetadata | null;
  } => {
    const { includeMemo, includeSummary, includeTranscript } = config;
    const metadata: ExportMetadata = {
      title: sessionTitle || t`Untitled`,
      createdAt: sessionCreatedAt
        ? formatDate(sessionCreatedAt, i18n.locale)
        : "",
      participants: participantNames,
      eventTitle: null,
      duration: transcriptDuration,
    };

    let memoMd: string | null = null;
    if (includeMemo) {
      const memo = getMemoMd();
      if (memo) memoMd = memo;
    }

    const parts: string[] = [];

    if (includeSummary) {
      const summary = getSummaryMd();
      if (summary) parts.push(summary);
    }

    return {
      enhancedMd: parts.join("\n\n"),
      memoMd,
      transcript:
        includeTranscript && transcriptItems.length > 0
          ? {
              items: transcriptItems.map(({ speaker, text }) => ({
                speaker,
                text,
              })),
            }
          : null,
      metadata,
    };
  };

  const { mutate, isPending, error } = useMutation({
    // The submitted options travel as mutation variables: React Query runs
    // the latest render's callbacks, so reading state in onSuccess (or even
    // in a late-starting mutationFn) would see selections changed while the
    // write is pending.
    mutationFn: async (submitted: ExportConfig) => {
      const { values } = await getStoredSettingValues();
      const directory = values.export_directory || (await downloadDir());
      const sanitizedTitle = (
        (sessionTitle ?? t`Untitled`).trim() || t`Untitled`
      ).replace(/[<>:"/\\|?*]/g, "_");
      const timestamp = new Date().toISOString().replace(/[:.]/g, "-");
      const filename = `${sanitizedTitle}_${timestamp}.${submitted.format}`;
      const defaultPath = await join(directory, filename);
      // App Store sandbox grants must be reacquired after relaunch.
      const path = isAppStoreBuild()
        ? await save({
            defaultPath,
            filters: [
              {
                name: submitted.format.toUpperCase(),
                extensions: [submitted.format],
              },
            ],
          })
        : defaultPath;
      if (!path) return null;

      if (isSubtitleFormat(submitted.format)) {
        const result = await fs2Commands.writeTextFile(
          path,
          renderSubtitles(transcriptItems, submitted.format, {
            speakers: includeSpeakers,
          }),
        );
        if (result.status === "error") {
          throw new Error(result.error);
        }
      } else if (submitted.format === "pdf" || submitted.format === "docx") {
        const exportContent = buildDocumentContent(submitted);
        const result =
          submitted.format === "pdf"
            ? await exportCommands.export(path, exportContent)
            : await exportCommands.exportDocx(path, exportContent);
        if (result.status === "error") {
          throw new Error(result.error);
        }
      } else {
        const textContent =
          submitted.format === "md"
            ? (await markdownFrontmatter(sessionId)) + buildMdContent(submitted)
            : submitted.format === "org"
              ? buildOrgContent(submitted)
              : buildTxtContent(submitted);
        const result = await fs2Commands.writeTextFile(path, textContent);
        if (result.status === "error") {
          throw new Error(result.error);
        }
      }

      return path;
    },
    onSuccess: (path, submitted) => {
      if (!path) return;
      persistExportConfig({
        export_format: submitted.format,
        export_include_memo: submitted.includeMemo,
        export_include_summary: submitted.includeSummary,
        export_include_transcript: submitted.includeTranscript,
      });
      void openerCommands.revealItemInDir(path);
      onOpenChange(false);
    },
    onError: console.error,
  });

  const subtitles = isSubtitleFormat(format);
  const hasAnyContentSelected = subtitles
    ? transcriptItems.length > 0
    : includeMemo || includeSummary || includeTranscript;
  const isTranscriptPending =
    (subtitles || includeTranscript) && isTranscriptLoading;
  if (!open) {
    return null;
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        overlayClassName="bg-scrim"
        className={cn([
          "w-full max-w-xs gap-0 border-0 bg-transparent p-4 shadow-none sm:rounded-none",
          "[&>button:last-child]:hidden",
        ])}
      >
        <div
          className={cn([
            "bg-layer-1 shadow-overlay rounded-md",
            "flex flex-col gap-4 p-5 text-center",
          ])}
        >
          <div className="flex flex-col gap-1">
            <DialogTitle className="text-base leading-normal font-semibold">
              <Trans>Export</Trans>
            </DialogTitle>
            <DialogDescription className="text-muted-foreground text-sm">
              <Trans>Choose a file format and what to include.</Trans>
            </DialogDescription>
          </div>

          <div className="flex flex-col gap-4">
            <div className="flex flex-col gap-2">
              <span className="text-sm font-medium">
                <Trans>File format</Trans>
              </span>
              <div className="flex flex-wrap justify-center gap-x-4 gap-y-2">
                {FILE_FORMATS.map((f) => (
                  <label
                    key={f}
                    className="flex cursor-pointer items-center gap-1.5 text-sm"
                  >
                    <input
                      type="radio"
                      name="export-format"
                      checked={format === f}
                      onChange={() => setFormat(f)}
                      className="accent-primary"
                    />
                    {f === "md"
                      ? "Markdown"
                      : f === "docx"
                        ? "Word"
                        : f === "org"
                          ? "Org"
                          : f === "vtt"
                            ? "WebVTT"
                            : f.toUpperCase()}
                  </label>
                ))}
              </div>
            </div>

            {subtitles ? (
              <div className="flex flex-col gap-2">
                <label className="flex cursor-pointer items-center justify-center gap-1.5 text-sm">
                  <input
                    type="checkbox"
                    checked={includeSpeakers}
                    onChange={(e) => setIncludeSpeakers(e.target.checked)}
                    className="accent-primary"
                  />
                  <Trans>Speaker names</Trans>
                </label>
                {!isTranscriptLoading && transcriptItems.length === 0 && (
                  <p className="text-muted-foreground text-xs">
                    <Trans>This note has no transcript to export.</Trans>
                  </p>
                )}
              </div>
            ) : (
              <div className="flex flex-col gap-2">
                <span className="text-sm font-medium">
                  <Trans>Include</Trans>
                </span>
                <div className="flex justify-center gap-4">
                  {(
                    [
                      [
                        "memo",
                        <Trans>Memo</Trans>,
                        includeMemo,
                        setIncludeMemo,
                      ],
                      [
                        "summary",
                        <Trans>Summary</Trans>,
                        includeSummary,
                        setIncludeSummary,
                      ],
                      [
                        "transcript",
                        <Trans>Transcript</Trans>,
                        includeTranscript,
                        setIncludeTranscript,
                      ],
                    ] as const
                  ).map(([id, label, checked, setter]) => (
                    <label
                      key={id}
                      className="flex cursor-pointer items-center gap-1.5 text-sm"
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) => setter(e.target.checked)}
                        className="accent-primary"
                      />
                      {label}
                    </label>
                  ))}
                </div>
              </div>
            )}
          </div>

          {error && (
            <p role="alert" className="text-danger text-xs">
              <Trans>
                Could not export. Check the export location in Settings and try
                again.
              </Trans>
            </p>
          )}
          <button
            onClick={() =>
              mutate({ format, includeMemo, includeSummary, includeTranscript })
            }
            disabled={
              isPending || isTranscriptPending || !hasAnyContentSelected
            }
            className="bg-primary text-primary-foreground shadow-button-contrast hover:bg-primary/90 h-9 w-full rounded-xl text-sm font-medium transition-[background-color,opacity] duration-200 ease-out disabled:cursor-not-allowed disabled:opacity-40"
          >
            {isPending
              ? t`Exporting...`
              : isTranscriptPending
                ? t`Preparing transcript...`
                : t`Export`}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
