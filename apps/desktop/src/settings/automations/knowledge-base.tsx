import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useMemo } from "react";

import { Trash, Warning } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLanguageModel } from "~/ai/hooks";
import {
  type KnowledgeFact,
  type KnowledgeTopic,
  parseKnowledgeTopics,
  updateKnowledgeBase,
} from "~/automations/knowledge-base";
import { openCitedSource } from "~/session/citations/open";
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
            Librelog's MCP server look things up in it. Librelog checks each
            fact against the transcript and your notes, without AI, and marks
            the ones it can't find. Sensitive and locked notes are left out.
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

const isUnconfirmed = (fact: KnowledgeFact) =>
  fact.check === "not_found" || fact.check === "summary_only";

function FactItem({ fact }: { fact: KnowledgeFact }) {
  const { t } = useLingui();
  return (
    <li>
      {fact.text}{" "}
      <button
        type="button"
        title={fact.quote ? `“${fact.quote}”` : t`Open the meeting`}
        onClick={() =>
          openCitedSource(
            fact.sessionId,
            fact.check === "found" && fact.quoteMs === undefined
              ? { note: true }
              : { ms: fact.quoteMs ?? null },
          )
        }
        className="hover:text-foreground focus-visible:text-foreground underline underline-offset-2"
      >
        {fact.meetingTitle || t`Untitled`}
      </button>
      {isUnconfirmed(fact) ? (
        <span className="text-danger ml-1.5 inline-flex items-center gap-1 align-bottom">
          <Warning size={12} aria-hidden />
          {fact.check === "not_found" ? (
            <Trans>Quote not found in the meeting</Trans>
          ) : (
            <Trans>Only the summary says this</Trans>
          )}
        </span>
      ) : null}
    </li>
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
  const unconfirmed = topic.facts.filter(isUnconfirmed).length;
  return (
    <li className="flex items-start gap-2">
      <details className="min-w-0 flex-1 text-xs">
        <summary className="cursor-pointer font-medium">
          {topic.title}{" "}
          <span className="text-muted-foreground font-normal">
            ({topic.facts.length})
          </span>
          {unconfirmed > 0 ? (
            <span className="text-muted-foreground font-normal">
              {" · "}
              <Plural
                value={unconfirmed}
                one="# to confirm"
                other="# to confirm"
              />
            </span>
          ) : null}
        </summary>
        <ul className="text-muted-foreground mt-1 flex list-disc flex-col gap-1 pl-5">
          {topic.facts.map((fact) => (
            <FactItem key={`${fact.sessionId}:${fact.text}`} fact={fact} />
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
