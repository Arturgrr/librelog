import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { ask, open as selectFolder } from "@tauri-apps/plugin-dialog";
import { useRef } from "react";

import { type CodingAgent, commands as agentPlugin } from "@anlg/plugin-agent";
import { Plus, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { CODING_AGENT_NAMES, isCodingAgent } from "./agents";
import {
  closeCodingAgent,
  runCodingAgent,
  type RunningAgent,
  selectCodingAgent,
  showTerminal,
  useCodingAgents,
} from "./terminals";

import { useSession } from "~/session/queries";
import { SettingsPageTitle } from "~/settings/page-title";
import { setSettingValue } from "~/settings/queries";
import { unwrap } from "~/settings/servers/api";
import { useConfigValue } from "~/shared/config";
import { StandardContentWrapper } from "~/shared/main";

export function TabContentCodingAgent() {
  const running = useCodingAgents((state) => state.running);
  const selected = useCodingAgents((state) => state.selected);
  const shown = running.find((entry) => entry.id === selected);
  return (
    <StandardContentWrapper>
      <div className="flex h-full min-h-0 flex-col gap-3 p-4">
        {running.length > 0 && (
          <RunningAgents running={running} selected={shown?.id ?? null} />
        )}
        {shown ? <AgentTerminal key={shown.id} entry={shown} /> : <NewAgent />}
      </div>
    </StandardContentWrapper>
  );
}

function folderName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function RunningAgents({
  running,
  selected,
}: {
  running: RunningAgent[];
  selected: string | null;
}) {
  const { t } = useLingui();
  const close = useMutation({
    mutationFn: async (entry: RunningAgent) => {
      const name = CODING_AGENT_NAMES[entry.agent];
      if (entry.exited === null) {
        const confirmed = await ask(
          t`${name} and everything it started stop now.`,
          {
            title: t`End ${name}?`,
            kind: "warning",
            okLabel: t`End`,
            cancelLabel: t`Cancel`,
          },
        );
        if (!confirmed) return;
      }
      await closeCodingAgent(entry.id);
    },
    onError: (error) => toast.error(error.message),
  });
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-1">
      {running.map((entry) => {
        const name = CODING_AGENT_NAMES[entry.agent];
        return (
          <div
            key={entry.id}
            className={cn([
              "flex items-center rounded-md",
              entry.id === selected && "bg-accent",
            ])}
          >
            <Button
              type="button"
              size="sm"
              variant="ghost"
              aria-pressed={entry.id === selected}
              title={entry.folder}
              onClick={() => selectCodingAgent(entry.id)}
            >
              {name} · {folderName(entry.folder)}
              {entry.waiting && (
                <span className="text-xs text-amber-700 dark:text-amber-400">
                  <Trans>Waiting for you</Trans>
                </span>
              )}
              {entry.exited !== null && (
                <span className="text-muted-foreground text-xs">
                  <Trans>Ended</Trans>
                </span>
              )}
            </Button>
            <Button
              type="button"
              size="icon"
              variant="ghost"
              className="size-6"
              aria-label={t`Close ${name}`}
              onClick={() => close.mutate(entry)}
            >
              <X className="size-3.5" />
            </Button>
          </div>
        );
      })}
      <Button
        type="button"
        size="icon"
        variant="ghost"
        className="size-7"
        aria-label={t`New agent`}
        onClick={() => selectCodingAgent(null)}
      >
        <Plus className="size-4" />
      </Button>
    </div>
  );
}

function AgentTerminal({ entry }: { entry: RunningAgent }) {
  const host = useRef<HTMLDivElement>(null);
  useMountEffect(() =>
    host.current ? showTerminal(entry.id, host.current) : undefined,
  );
  return (
    <div className="min-h-0 flex-1 rounded-lg bg-[#16181c] p-2">
      <div ref={host} className="h-full overflow-hidden" />
    </div>
  );
}

function NewAgent() {
  const { t } = useLingui();
  const draft = useCodingAgents((state) => state.draft);
  const preferred = useConfigValue("coding_agent");
  const folder = useConfigValue("coding_agent_folder");
  const session = useSession(draft.sessionId ?? "");
  const installed = useQuery({
    queryKey: ["coding-agents"],
    queryFn: () => unwrap(agentPlugin.codingAgents()),
  });
  const available = installed.data?.map((entry) => entry.agent) ?? [];
  const agent: CodingAgent | undefined =
    isCodingAgent(preferred) && available.includes(preferred)
      ? preferred
      : available[0];
  const run = useMutation({
    mutationFn: () => runCodingAgent({ agent: agent!, folder, draft }),
    onError: (error) => toast.error(error.message),
  });
  const choose = useMutation({
    mutationFn: async () => {
      const chosen = await selectFolder({
        directory: true,
        defaultPath: folder || undefined,
        title: t`Choose the folder the agent works in`,
      });
      if (typeof chosen === "string")
        await setSettingValue("coding_agent_folder", chosen);
    },
    onError: (error) => toast.error(error.message),
  });

  return (
    <form
      className="mx-auto flex w-full max-w-2xl flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        run.mutate();
      }}
    >
      <SettingsPageTitle title={t`Coding agent`} />
      <p className="text-muted-foreground text-sm">
        <Trans>
          Runs the agent installed on this computer, with your own account. It
          asks here before it changes files, unless you already allowed that in
          its own settings; commands that only read may run without asking. It
          stops when Librelog quits.
        </Trans>
      </p>
      {installed.data?.length === 0 && (
        <p className="text-sm">
          <Trans>
            No agent found. Install Claude Code, Codex or OpenCode, then open
            this page again.
          </Trans>
        </p>
      )}
      {draft.sessionId && (
        <div className="bg-muted/40 flex items-center justify-between gap-2 rounded-md px-3 py-2 text-sm">
          <span className="min-w-0 truncate">
            <Trans>With the meeting</Trans>{" "}
            <strong className="font-medium">
              {session?.title || t`Untitled`}
            </strong>
          </span>
          <Button
            type="button"
            size="icon"
            variant="ghost"
            className="size-6"
            aria-label={t`Leave the meeting out`}
            onClick={() =>
              useCodingAgents.setState({ draft: { ...draft, sessionId: null } })
            }
          >
            <X className="size-3.5" />
          </Button>
        </div>
      )}
      <Textarea
        aria-label={t`Task`}
        placeholder={t`What should it do? Leave empty to talk to it in its terminal.`}
        rows={6}
        value={draft.task}
        onChange={(event) =>
          useCodingAgents.setState({
            draft: { ...draft, task: event.target.value },
          })
        }
      />
      <div className="flex flex-wrap items-center gap-2">
        <Select
          value={agent ?? ""}
          onValueChange={(value) => void setSettingValue("coding_agent", value)}
          disabled={available.length === 0}
        >
          <SelectTrigger className="w-40" aria-label={t`Agent`}>
            <SelectValue placeholder={t`Agent`} />
          </SelectTrigger>
          <SelectContent>
            {available.map((entry) => (
              <SelectItem key={entry} value={entry}>
                {CODING_AGENT_NAMES[entry]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button
          type="button"
          variant="outline"
          className="max-w-72"
          title={folder || undefined}
          onClick={() => choose.mutate()}
        >
          <span className="truncate">
            {folder ? folderName(folder) : t`Choose folder…`}
          </span>
        </Button>
        <Button
          type="submit"
          className="ml-auto"
          disabled={!agent || !folder || run.isPending}
        >
          <Trans>Run</Trans>
        </Button>
      </div>
      {draft.sessionId && (
        <p className="text-muted-foreground text-xs">
          <Trans>
            The agent sends its provider the meeting's notes and transcript, as
            it does with the files it reads.
          </Trans>
        </p>
      )}
    </form>
  );
}
