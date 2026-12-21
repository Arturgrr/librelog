import type {
  DictationControlOutcome,
  DictationControlRequest,
  DictationControlState,
} from "@anlg/plugin-local-api";

import type { DictationPrint, useDictationStatus } from "~/dictation/state";

type Status = ReturnType<typeof useDictationStatus.getState>;

function stateOf(status: Status, enabled: boolean): DictationControlState {
  return {
    enabled,
    ready: status.ready,
    phase: status.phase,
    capturing: status.capturing,
    pending: status.pending,
    error: status.error,
  };
}

/**
 * Carries out a dictation command from the local API the way the shortcut
 * would, answering at once, or for a printing start once its dictation ends.
 */
export function answerDictationControl(
  request: DictationControlRequest,
  {
    enabled,
    status,
    prints,
  }: {
    enabled: boolean;
    status: () => Status;
    /** Printing dictations by request id, for the API to abandon. */
    prints: Map<string, DictationPrint>;
  },
): Promise<DictationControlOutcome> {
  const current = status();
  if (request.action === "status")
    return Promise.resolve({
      type: "done",
      state: stateOf(current, enabled),
      changed: false,
    });
  if (!enabled || !current.control)
    return Promise.resolve({
      type: "failed",
      code: "dictation_off",
      message: "Dictation is off. Turn it on in Librelog's Settings.",
    });
  if (!request.print) {
    const changed = current.control.run(
      request.action,
      undefined,
      request.microphone,
    );
    return Promise.resolve({
      type: "done",
      state: stateOf(status(), enabled),
      changed,
    });
  }
  if (current.capturing)
    return Promise.resolve({
      type: "failed",
      code: "busy",
      message: "A dictation is already recording.",
    });
  return new Promise((resolve) => {
    const print: DictationPrint = {
      settle: (result) => {
        prints.delete(request.id);
        resolve(
          result.type === "printed"
            ? { ...result, state: stateOf(status(), enabled) }
            : result,
        );
      },
    };
    prints.set(request.id, print);
    current.control?.run("start", print, request.microphone);
  });
}
