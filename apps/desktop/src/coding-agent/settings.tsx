import { Trans, useLingui } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { prepareCodingAgent } from "./terminals";

import { DictationActionShortcut } from "~/settings/dictation-shortcut-extra";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";

/** Where the coding agent page is opened from, and its spoken task's shortcut. */
export function CodingAgentSection() {
  const { t } = useLingui();
  const dictation = useConfigValue("dictation_enabled");
  // Its sandbox runs no other program.
  if (isAppStoreBuild()) return null;
  return (
    <section className="flex flex-col gap-4">
      <h2 className="font-sans text-lg font-semibold">
        <Trans>Coding agent</Trans>
      </h2>
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>
            Run Claude Code, Codex or OpenCode inside Librelog, in a folder you
            choose. A note's menu opens it with that meeting.
          </Trans>
        </p>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => prepareCodingAgent({})}
        >
          <Trans>Open</Trans>
        </Button>
      </div>
      <DictationActionShortcut
        setting="coding_task_shortcut"
        id="coding-task-shortcut"
        title={<Trans>Speak a task</Trans>}
        description={
          dictation ? (
            <Trans>
              Press it, say what the agent should do and press it again. You
              check the text before the agent runs it.
            </Trans>
          ) : (
            <Trans>
              Speaks a task to the agent. Turn on dictation to use it.
            </Trans>
          )
        }
        captureLabel={t`New shortcut to speak a task`}
      />
    </section>
  );
}
