import { ToolChangeSetting } from "./change-setting";
import { ToolDraftCalendarEvent, ToolDraftEmail } from "./drafts";
import { ToolEditMemo, ToolEditSummary } from "./edit-summary";
import { ToolGeneric } from "./generic";
import { ToolMcpCall } from "./mcp-call";
import { ToolSearchMeetings } from "./search-meetings";
import { ToolUpdatePromptTemplate } from "./update-prompt-template";

import type { Part } from "~/chat/components/message/types";
import { MCP_TOOL_PREFIX } from "~/chat/mcp/servers";

type ToolComponent = (props: { part: Part }) => React.ReactNode;

const toolRegistry: Record<string, ToolComponent> = {
  "tool-list_meetings": ToolSearchMeetings as ToolComponent,
  "tool-search_meetings": ToolSearchMeetings as ToolComponent,
  "tool-search_sessions": ToolSearchMeetings as ToolComponent,
  "tool-edit_memo": ToolEditMemo as ToolComponent,
  "tool-edit_summary": ToolEditSummary as ToolComponent,
  "tool-update_prompt_template": ToolUpdatePromptTemplate as ToolComponent,
  "tool-change_setting": ToolChangeSetting as ToolComponent,
  "tool-draft_email": ToolDraftEmail as ToolComponent,
  "tool-draft_calendar_event": ToolDraftCalendarEvent as ToolComponent,
};

export function Tool({ part }: { part: Part }) {
  const Renderer = toolRegistry[part.type];
  if (Renderer) {
    return <Renderer part={part} />;
  }
  if (part.type.startsWith(`tool-${MCP_TOOL_PREFIX}`)) {
    return <ToolMcpCall part={part as Record<string, unknown>} />;
  }
  return <ToolGeneric part={part as Record<string, unknown>} />;
}
