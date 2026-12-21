import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useMemo } from "react";

import { Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLanguageModel } from "~/ai/hooks";
import {
  type KnowledgeTopic,
  parseKnowledgeTopics,
  updateKnowledgeBase,
} from "~/automations/knowledge-base";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * Topic pages your AI model keeps from your meetings: facts about projects,
 * clients and decisions, each with the meeting it came from. The chat and
 * agents connected to the MCP server read them.
 */
export function KnowledgeBaseSection() {
  const { t } = useLingui();
  const model = useLanguageModel();
  const enabled = useConfigValue("knowledge_base_enabled");
  const setEnabled = useSetSettingValue("knowledge_base_enabled");
  const raw = useConfigValue("knowledge_base_topics");
  const setRaw = useSetSettingValue("knowledge_base_topics");
  const updatedAt = useConfigValue("knowledge_base_updated_at");
  const topics = useMemo(() => parseKnowledgeTopics(raw), [raw]);

  const update = useMutation({
    mutationFn: async () => {
      if (!model) throw new Error(t`Choose an AI model in Settings first.`);
      return updateKnowledgeBase({ model, topics, updatedAt });
    },
    onSuccess: (read) => {
      if (read === 0) toast(t`There are no new meetings to read.`);
    },
    onError: (error) =>
      toast.error(t`The knowledge base could not be updated`, {
        description: error.message,
      }),
  });

  return (
    <section className="border-border flex flex-col gap-4 rounded-lg border p-5">
      <div className="flex flex-col gap-1">
        <h3 className="text-sm font-semibold">
          <Trans>Knowledge base</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Your AI model reads new meetings and keeps what is worth remembering
            on topic pages, such as a project, a client or a process, each fact
            with the meeting it came from. The chat and agents connected to
            Librelog's MCP server look things up in it. Sensitive and locked
            notes are left out.
          </Trans>
        </p>
      </div>
      <SettingSwitchRow
        title={<Trans>Update every day</Trans>}
        description={
          <Trans>
            Reads the meetings since the last update while Librelog is open. The
            first update reads the last month.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {topics.length > 0 ? (
        <ul className="flex max-h-96 flex-col gap-1 overflow-y-auto">
          {topics.map((topic) => (
            <TopicRow
              key={topic.title}
              topic={topic}
              onDelete={() =>
                setRaw(
                  JSON.stringify(
                    topics.filter((other) => other.title !== topic.title),
                  ),
                )
              }
            />
          ))}
        </ul>
      ) : (
        <p className="text-muted-foreground text-xs">
          <Trans>No topics yet.</Trans>
        </p>
      )}
      <div className="flex justify-end">
        <Button
          size="sm"
          variant="outline"
          disabled={!model || update.isPending}
          onClick={() => update.mutate()}
        >
          {update.isPending ? (
            <Trans>Updating…</Trans>
          ) : (
            <Trans>Update now</Trans>
          )}
        </Button>
      </div>
    </section>
  );
}

function TopicRow({
  topic,
  onDelete,
}: {
  topic: KnowledgeTopic;
  onDelete: () => void;
}) {
  const { t } = useLingui();
  return (
    <li className="flex items-start gap-2">
      <details className="min-w-0 flex-1 text-xs">
        <summary className="cursor-pointer font-medium">
          {topic.title}{" "}
          <span className="text-muted-foreground font-normal">
            ({topic.facts.length})
          </span>
        </summary>
        <ul className="text-muted-foreground mt-1 flex list-disc flex-col gap-1 pl-5">
          {topic.facts.map((fact) => (
            <li key={`${fact.sessionId}:${fact.text}`}>
              {fact.text}{" "}
              <span className="opacity-70">— {fact.meetingTitle}</span>
            </li>
          ))}
        </ul>
      </details>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-6"
        aria-label={t`Delete ${topic.title}`}
        onClick={onDelete}
      >
        <Trash className="size-3" />
      </Button>
    </li>
  );
}
