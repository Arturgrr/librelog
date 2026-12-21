import { tool } from "ai";
import { z } from "zod";

import {
  parseKnowledgeTopics,
  searchKnowledge,
} from "~/automations/knowledge-base";
import { getStoredSettingValues } from "~/settings/queries";

export const buildSearchKnowledgeBaseTool = () =>
  tool({
    description:
      "Look up the user's knowledge base: topic pages of facts Librelog kept from their meetings (projects, clients, decisions, processes), each fact with its meeting's ID and date. Use it for questions about what is known on a topic across meetings; follow up with get_meeting for detail.",
    inputSchema: z.object({
      query: z
        .string()
        .optional()
        .describe(
          "Words the topic or its facts contain; leave out to list topics",
        ),
      limit: z.number().int().min(1).max(20).optional(),
    }),
    execute: async (params: { query?: string; limit?: number }) => {
      const { values } = await getStoredSettingValues();
      if (values.knowledge_base_enabled !== true) {
        return {
          status: "off",
          message:
            "The knowledge base is off. The user can turn it on in Settings › Automations.",
          topics: [],
        };
      }
      const topics = searchKnowledge(
        parseKnowledgeTopics(
          typeof values.knowledge_base_topics === "string"
            ? values.knowledge_base_topics
            : undefined,
        ),
        params.query ?? "",
        params.limit ?? 8,
      );
      return {
        status: "ok",
        topics: topics.map((topic) => ({
          title: topic.title,
          facts: topic.facts.map((fact) => ({
            text: fact.text,
            meeting_id: fact.sessionId,
            meeting_title: fact.meetingTitle,
            date: fact.date,
          })),
        })),
      };
    },
  });
