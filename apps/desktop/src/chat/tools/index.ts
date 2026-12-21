import type { InferToolInput, InferToolOutput } from "ai";

import type {
  GetMeetingInput,
  GetMeetingTranscriptInput,
  GetRecurringMeetingHistoryInput,
  ListMeetingsInput,
  Meeting,
  MeetingPage,
} from "@anlg/plugin-db";

import {
  buildAddDictionaryTermsTool,
  buildAddReplacementTool,
  buildRenameMeetingTool,
  buildSearchDictationsTool,
} from "./dictations";
import { buildDraftCalendarEventTool, buildDraftEmailTool } from "./drafts";
import { buildEditMemoTool } from "./edit-memo";
import { buildEditSummaryTool } from "./edit-summary";
import { buildReadFolderMaterialTool } from "./folder-materials";
import {
  buildCreateFolderTool,
  buildListFoldersTool,
  buildMoveMeetingsToFolderTool,
} from "./folders";
import { buildSearchKnowledgeBaseTool } from "./knowledge-base";
import { buildReviewMeetingsTool, type reviewMeetings } from "./meeting-report";
import {
  buildGetMeetingTool,
  buildGetMeetingTranscriptTool,
  buildGetRecurringMeetingHistoryTool,
  buildListMeetingsTool,
  getCitableMeetingTranscript,
} from "./meetings";
import { buildMoveMeetingContentsTool } from "./move-meeting-contents";
import {
  buildFindRelatedMeetingsTool,
  buildSearchMeetingContentTool,
} from "./note-files";
import { buildSearchContactsTool } from "./search-contacts";
import { buildSearchMeetingsTool } from "./search-meetings";
import {
  buildSemanticSearchTool,
  type SemanticSearchToolOutput,
} from "./semantic-search";
import { buildApplySessionCorrectionTool } from "./session-correction";
import { buildChangeSettingTool, buildGetSettingsTool } from "./settings";
import type { ContactSearchResult, ToolDependencies } from "./types";

import { buildLoadSkillTool } from "~/chat/skills";
import type { SearchFilters } from "~/search/contexts/engine/types";

export type { ToolDependencies };

function withToolLogging<T extends { execute?: (...args: any[]) => any }>(
  name: string,
  toolDef: T,
): T {
  if (typeof toolDef.execute !== "function") {
    return toolDef;
  }

  return {
    ...toolDef,
    execute: async (...args: Parameters<NonNullable<T["execute"]>>) => {
      if (import.meta.env.DEV) {
        console.log(`[chat/tool:start] ${name}`);
      }

      try {
        const result = await toolDef.execute!(...args);
        if (import.meta.env.DEV) {
          console.log(`[chat/tool:result] ${name}`);
        }
        return result;
      } catch (error) {
        if (import.meta.env.DEV) {
          console.error(`[chat/tool:error] ${name}`);
        }
        throw error;
      }
    },
  } as T;
}

export const buildChatTools = (deps: ToolDependencies) => ({
  list_folders: withToolLogging("list_folders", buildListFoldersTool()),
  create_folder: withToolLogging("create_folder", buildCreateFolderTool()),
  move_meetings_to_folder: withToolLogging(
    "move_meetings_to_folder",
    buildMoveMeetingsToFolderTool(),
  ),
  list_meetings: withToolLogging("list_meetings", buildListMeetingsTool()),
  get_meeting: withToolLogging("get_meeting", buildGetMeetingTool()),
  get_meeting_transcript: withToolLogging(
    "get_meeting_transcript",
    buildGetMeetingTranscriptTool(),
  ),
  get_recurring_meeting_history: withToolLogging(
    "get_recurring_meeting_history",
    buildGetRecurringMeetingHistoryTool(),
  ),
  review_meetings: withToolLogging(
    "review_meetings",
    buildReviewMeetingsTool(),
  ),
  search_meeting_content: withToolLogging(
    "search_meeting_content",
    buildSearchMeetingContentTool(deps),
  ),
  read_folder_material: withToolLogging(
    "read_folder_material",
    buildReadFolderMaterialTool(deps),
  ),
  find_related_meetings: withToolLogging(
    "find_related_meetings",
    buildFindRelatedMeetingsTool(deps),
  ),
  search_meetings: withToolLogging(
    "search_meetings",
    buildSearchMeetingsTool(deps),
  ),
  semantic_search: withToolLogging(
    "semantic_search",
    buildSemanticSearchTool(deps),
  ),
  search_contacts: withToolLogging(
    "search_contacts",
    buildSearchContactsTool(deps),
  ),
  search_knowledge_base: withToolLogging(
    "search_knowledge_base",
    buildSearchKnowledgeBaseTool(),
  ),
  edit_memo: withToolLogging("edit_memo", buildEditMemoTool(deps)),
  edit_summary: withToolLogging("edit_summary", buildEditSummaryTool(deps)),
  apply_session_correction: withToolLogging(
    "apply_session_correction",
    buildApplySessionCorrectionTool(deps),
  ),
  move_meeting_contents: withToolLogging(
    "move_meeting_contents",
    buildMoveMeetingContentsTool(deps),
  ),
  search_dictations: withToolLogging(
    "search_dictations",
    buildSearchDictationsTool(),
  ),
  add_dictionary_terms: withToolLogging(
    "add_dictionary_terms",
    buildAddDictionaryTermsTool(),
  ),
  add_replacement: withToolLogging(
    "add_replacement",
    buildAddReplacementTool(),
  ),
  rename_meeting: withToolLogging("rename_meeting", buildRenameMeetingTool()),
  get_settings: withToolLogging("get_settings", buildGetSettingsTool()),
  load_skill: withToolLogging("load_skill", buildLoadSkillTool()),
  change_setting: withToolLogging("change_setting", buildChangeSettingTool()),
  draft_email: withToolLogging("draft_email", buildDraftEmailTool()),
  draft_calendar_event: withToolLogging(
    "draft_calendar_event",
    buildDraftCalendarEventTool(),
  ),
});

type LocalTools = {
  load_skill: {
    input: InferToolInput<ReturnType<typeof buildLoadSkillTool>>;
    output: InferToolOutput<ReturnType<typeof buildLoadSkillTool>>;
  };
  get_settings: {
    input: InferToolInput<ReturnType<typeof buildGetSettingsTool>>;
    output: InferToolOutput<ReturnType<typeof buildGetSettingsTool>>;
  };
  change_setting: {
    input: InferToolInput<ReturnType<typeof buildChangeSettingTool>>;
    output: InferToolOutput<ReturnType<typeof buildChangeSettingTool>>;
  };
  search_knowledge_base: {
    input: InferToolInput<ReturnType<typeof buildSearchKnowledgeBaseTool>>;
    output: InferToolOutput<ReturnType<typeof buildSearchKnowledgeBaseTool>>;
  };
  search_dictations: {
    input: InferToolInput<ReturnType<typeof buildSearchDictationsTool>>;
    output: InferToolOutput<ReturnType<typeof buildSearchDictationsTool>>;
  };
  add_dictionary_terms: {
    input: InferToolInput<ReturnType<typeof buildAddDictionaryTermsTool>>;
    output: InferToolOutput<ReturnType<typeof buildAddDictionaryTermsTool>>;
  };
  add_replacement: {
    input: InferToolInput<ReturnType<typeof buildAddReplacementTool>>;
    output: InferToolOutput<ReturnType<typeof buildAddReplacementTool>>;
  };
  rename_meeting: {
    input: InferToolInput<ReturnType<typeof buildRenameMeetingTool>>;
    output: InferToolOutput<ReturnType<typeof buildRenameMeetingTool>>;
  };
  list_folders: {
    input: InferToolInput<ReturnType<typeof buildListFoldersTool>>;
    output: InferToolOutput<ReturnType<typeof buildListFoldersTool>>;
  };
  create_folder: {
    input: InferToolInput<ReturnType<typeof buildCreateFolderTool>>;
    output: InferToolOutput<ReturnType<typeof buildCreateFolderTool>>;
  };
  move_meetings_to_folder: {
    input: InferToolInput<ReturnType<typeof buildMoveMeetingsToFolderTool>>;
    output: InferToolOutput<ReturnType<typeof buildMoveMeetingsToFolderTool>>;
  };
  list_meetings: {
    input: ListMeetingsInput;
    output: MeetingPage;
  };
  get_meeting: {
    input: GetMeetingInput;
    output: Meeting;
  };
  get_meeting_transcript: {
    input: GetMeetingTranscriptInput;
    output: Awaited<ReturnType<typeof getCitableMeetingTranscript>>;
  };
  get_recurring_meeting_history: {
    input: GetRecurringMeetingHistoryInput;
    output: MeetingPage;
  };
  review_meetings: {
    input: InferToolInput<ReturnType<typeof buildReviewMeetingsTool>>;
    output: Awaited<ReturnType<typeof reviewMeetings>>;
  };
  search_meeting_content: {
    input: { query: string; meeting_ids?: string[]; limit?: number };
    output: {
      query: string;
      scanned?: number;
      message?: string;
      results: Array<{
        meeting_id: string;
        title: string;
        date: string | null;
        score: number;
        snippets: Array<{ section: string; text: string }>;
      }>;
    };
  };
  read_folder_material: {
    input: { materialId: string; maxChars?: number };
    output: {
      status: "ok" | "error";
      message?: string;
      materialId?: string;
      filename?: string;
      contentType?: string;
      sizeBytes?: number;
      readable?: boolean;
      truncated?: boolean;
      contextText?: string;
    };
  };
  find_related_meetings: {
    input: { meeting_id?: string; limit?: number };
    output: {
      status: "ok" | "error";
      message?: string;
      meeting_id?: string;
      title?: string;
      results: Array<{
        meeting_id: string;
        title: string;
        date: string | null;
        score: number;
        reasons: string[];
      }>;
    };
  };
  search_meetings: {
    input: {
      query?: string;
      filters?: {
        created_at?:
          | ({
              kind: "absolute";
            } & NonNullable<SearchFilters["created_at"]>)
          | {
              kind: "relative";
              recent_days: number;
            };
      };
      limit?: number;
    };
    output: {
      results: Array<{
        id: string;
        title: string;
        excerpt: string;
        score: number;
        created_at: number;
      }>;
      contextText?: string | null;
    };
  };
  semantic_search: {
    input: { query: string; from?: string; to?: string; limit?: number };
    output: SemanticSearchToolOutput;
  };
  search_contacts: {
    input: { query: string; limit?: number };
    output: {
      query: string;
      results: ContactSearchResult[];
    };
  };
  edit_memo: {
    input: { sessionId?: string; content: string };
    output: {
      status: string;
      message?: string;
    };
  };
  edit_summary: {
    input: { sessionId?: string; enhancedNoteId?: string; content: string };
    output: {
      status: string;
      message?: string;
      candidates?: Array<{
        enhancedNoteId: string;
        title: string;
        templateId?: string;
        position?: number;
      }>;
    };
  };
  apply_session_correction: {
    input: {
      sessionId?: string;
      target?: "summary" | "transcript" | "summary_and_transcript";
      enhancedNoteId?: string;
      oldText: string;
      newText: string;
      dictionaryTerms?: string[];
    };
    output: {
      status: string;
      message?: string;
      sessionId?: string;
      summaryChanges?: Array<{
        enhancedNoteId: string;
        title: string;
        replacements: number;
      }>;
      transcriptChanges?: Array<{
        transcriptId: string;
        wordReplacements: number;
        memoReplacements: number;
      }>;
      titleChange?: {
        replacements: number;
        nextTitle: string;
      };
      dictionaryChanges?: {
        addedTerms: string[];
      };
    };
  };
  move_meeting_contents: {
    input: {
      sourceMeetingId?: string;
      targetMeetingId: string;
    };
    output: {
      status: string;
      message?: string;
      sourceMeetingId?: string;
      targetMeetingId?: string;
      sourceTitle?: string;
      targetTitle?: string;
      moved?: {
        recording: boolean;
        transcripts: number;
        summaries: number;
        notes: boolean;
        actionItems: number;
      };
    };
  };
};

type DraftTools = {
  draft_email: {
    input: { to?: string[]; cc?: string[]; subject: string; body: string };
    output: { status: string; message?: string };
  };
  draft_calendar_event: {
    input: {
      title: string;
      start: string;
      durationMinutes?: number;
      description?: string;
      location?: string;
      attendees?: string[];
    };
    output: { status: string; message?: string };
  };
};

export type Tools = LocalTools & DraftTools;

export type ToolPartType = `tool-${keyof Tools}`;
