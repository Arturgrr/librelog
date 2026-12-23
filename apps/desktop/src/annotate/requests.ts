import type { AnnotatePhase } from "./flow";

/** An agent asking the person to record something for it. */
export type AnnotationRequest = {
  id: string;
  message: string;
  from: string | null;
};

export type RequestState =
  | { state: "recording" | "preparing" | "declined" | "expired" }
  | { state: "done"; annotation_id: string }
  | { state: "failed"; message: string };

/** How long a request nobody answered stays: the agent has long gone on. */
export const REQUEST_EXPIRES_MS = 30 * 60_000;

/** The native notification's key, to tell its answer from the others'. */
export const requestKey = (id: string) => `annotation-request:${id}`;

/**
 * The request the next annotation answers. Asking never records: only the
 * person starts, with the shortcut or the request's own button, and the
 * annotation they make then is the answer.
 */
export function createAnnotationRequests(deps: {
  /** Tells the agent, through the local API. */
  report: (id: string, state: RequestState) => void;
  show: (request: AnnotationRequest) => void;
  hide: (request: AnnotationRequest) => void;
  /** Why it can't record now, in words for the agent; null when it can. */
  unavailable: () => string | null;
}) {
  let pending: AnnotationRequest | null = null;
  // The person started recording since it was asked.
  let answering = false;
  let expiry: ReturnType<typeof setTimeout> | undefined;

  const end = (state: RequestState) => {
    if (!pending) return;
    const request = pending;
    pending = null;
    answering = false;
    clearTimeout(expiry);
    deps.hide(request);
    deps.report(request.id, state);
  };

  return {
    ask(request: AnnotationRequest, phase: AnnotatePhase) {
      const reason = deps.unavailable();
      if (reason || phase !== "idle") {
        deps.report(request.id, {
          state: "failed",
          message:
            reason ?? "The person is recording another annotation right now.",
        });
        return;
      }
      // The local API already told the earlier one it was replaced.
      if (pending) deps.hide(pending);
      clearTimeout(expiry);
      pending = request;
      answering = false;
      expiry = setTimeout(() => end({ state: "expired" }), REQUEST_EXPIRES_MS);
      deps.show(request);
    },
    decline(id: string) {
      if (pending?.id === id && !answering) end({ state: "declined" });
    },
    onPhase(phase: AnnotatePhase) {
      if (!pending) return;
      if (phase === "recording" && !answering) {
        answering = true;
        clearTimeout(expiry);
        deps.hide(pending);
        deps.report(pending.id, { state: "recording" });
      } else if (answering && phase === "transcribing") {
        deps.report(pending.id, { state: "preparing" });
      } else if (answering && phase === "idle") {
        // Ready answers before the flow is idle: this one was discarded or
        // failed.
        end({ state: "declined" });
      }
    },
    ready(annotationId: string) {
      if (answering) end({ state: "done", annotation_id: annotationId });
    },
    failed(message: string) {
      if (answering) end({ state: "failed", message });
    },
    /** Annotate was turned off or the window is going. */
    close(message: string) {
      end({ state: "failed", message });
    },
    get pending() {
      return pending;
    },
  };
}
