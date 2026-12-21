import { Trans, useLingui } from "@lingui/react/macro";
import { emit, listen } from "@tauri-apps/api/event";
import { useState } from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { Streamdown } from "streamdown";

import { commands as windows } from "@anlg/plugin-windows";
import { Copy, X } from "@anlg/ui/components/icons";
import { streamdownIcons } from "@anlg/ui/components/streamdown-icons";
import { Button } from "@anlg/ui/components/ui/button";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  ANSWER_PANEL_READY,
  ANSWER_PANEL_STATE,
  ANSWER_PANEL_STOP,
  type AnswerPanelState,
} from "./answer-panel";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { StandaloneWindowShell } from "~/shared/window-shell";

async function hide() {
  const result = await windows.windowHide({ type: "answerPanel" });
  if (result.status === "error") console.error(result.error);
}

/**
 * The answer panel's window: the question asked by voice and the answer the
 * main window streams into it. Escape closes it; it stays over other apps
 * until then, so the answer can be read beside the work.
 */
export function AnswerPanelScreen() {
  const { t } = useLingui();
  const [state, setState] = useState<AnswerPanelState | null>(null);

  useMountEffect(() => {
    const stop = listen<AnswerPanelState>(ANSWER_PANEL_STATE, ({ payload }) =>
      setState(payload),
    );
    void stop.then(() => emit(ANSWER_PANEL_READY));
    return () => void stop.then((unlisten) => unlisten());
  });

  useHotkeys("esc", () => void hide(), { enableOnFormTags: true }, []);

  const answering = state?.status === "answering";

  return (
    <StandaloneWindowShell>
      <div className="bg-background text-foreground flex h-full flex-col gap-3 p-4 pt-10">
        <div className="flex items-start justify-between gap-3">
          <p className="text-muted-foreground min-w-0 flex-1 text-sm">
            {state?.question ?? <Trans>Ask your assistant by voice.</Trans>}
          </p>
          <Button
            size="icon"
            variant="ghost"
            aria-label={t`Close`}
            onClick={() => void hide()}
          >
            <X className="size-4" />
          </Button>
        </div>
        <div className="scrollbar-soft min-h-0 flex-1 overflow-y-auto text-sm">
          {state?.answer ? (
            <Streamdown
              icons={streamdownIcons}
              className="overflow-wrap-anywhere min-w-0"
              caret="block"
              isAnimating={answering}
              linkSafety={{ enabled: false }}
            >
              {state.answer}
            </Streamdown>
          ) : answering ? (
            <p className="text-muted-foreground">
              <Trans>Thinking…</Trans>
            </p>
          ) : null}
          {state?.status === "failed" && state.error && (
            <p className="text-destructive mt-2 text-xs" role="alert">
              {localizeExternalMessage(state.error)}
            </p>
          )}
        </div>
        <div className="flex justify-end gap-2">
          {answering ? (
            <Button
              size="sm"
              variant="outline"
              onClick={() => void emit(ANSWER_PANEL_STOP)}
            >
              <Trans>Stop</Trans>
            </Button>
          ) : (
            <Button
              size="sm"
              variant="outline"
              disabled={!state?.answer}
              onClick={() =>
                void navigator.clipboard.writeText(state?.answer ?? "")
              }
            >
              <Copy className="size-4" />
              <Trans>Copy</Trans>
            </Button>
          )}
        </div>
      </div>
    </StandaloneWindowShell>
  );
}
