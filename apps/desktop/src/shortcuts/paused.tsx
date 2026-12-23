import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { Pause } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { useDictationStatus } from "~/dictation/state";
import { Notice } from "~/shared/ui/page";

/** Paused from the tray: nothing is registered until they are resumed. */
export function PausedShortcuts() {
  const paused = useDictationStatus((state) => state.shortcutsPaused);
  const resume = useMutation({
    mutationFn: () => shortcutCommands.setShortcutsPaused(false),
  });
  if (!paused) return null;
  return (
    <Notice
      icon={Pause}
      action={
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={resume.isPending}
          onClick={() => resume.mutate()}
        >
          <Trans>Resume shortcuts</Trans>
        </Button>
      }
    >
      <Trans>
        Librelog's shortcuts are paused. They stay off until you resume them or
        quit Librelog.
      </Trans>
    </Notice>
  );
}
