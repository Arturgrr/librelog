import {
  type AutomationTrigger,
  commands as localApiCommands,
} from "@anlg/plugin-local-api";

// Any window may call these; the Rust core (`crates/automation-runtime`) queues
// the note and the main window's `AutomationsLifecycle` carries its runs out.

export function runMeetingCompletedAutomations(
  sessionId: string,
): Promise<void> {
  return trigger("meeting_completed", sessionId);
}

export function runNoteEnhancedAutomations(sessionId: string): Promise<void> {
  return trigger("note_enhanced", sessionId);
}

export function runSpeakersNamedAutomations(sessionId: string): Promise<void> {
  return trigger("speakers_named", sessionId);
}

async function trigger(
  trigger: AutomationTrigger,
  sessionId: string,
): Promise<void> {
  try {
    const result = await localApiCommands.triggerAutomations(
      trigger,
      sessionId,
    );
    if (result.status === "error") throw new Error(result.error);
  } catch (error) {
    console.error(`[automations] ${trigger} could not be told`, error);
  }
}
