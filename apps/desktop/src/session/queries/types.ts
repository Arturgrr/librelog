export type SessionRecord = {
  id: string;
  user_id: string;
  created_at: string;
  folder_id: string;
  title: string;
  raw_md: string;
  raw_template_id: string;
  locked: boolean;
  /** No audio is kept, and agents, the CLI and MCP don't see it. */
  sensitive: boolean;
};

export type AppliedTemplateSnapshot = {
  templateId: string;
  sections: string[];
};

export type SessionChanges = Partial<
  Pick<
    SessionRecord,
    | "created_at"
    | "folder_id"
    | "locked"
    | "sensitive"
    | "raw_md"
    | "raw_template_id"
    | "title"
  >
> & {
  raw_template_snapshot?: AppliedTemplateSnapshot;
};

export type SessionSummaryRecord = {
  id: string;
  title: string;
  created_at: string;
};

export type EnhancedNoteRecord = {
  id: string;
  sessionId: string;
  title: string;
  content: string;
  templateId: string;
  position: number;
};

export type SessionParticipantRecord = {
  id: string;
  sessionId: string;
  humanId: string;
  source: string;
  name: string;
  email: string;
  jobTitle: string;
  linkedinUsername: string;
  organizationId: string;
  organizationName: string;
  isSelf: boolean;
};
