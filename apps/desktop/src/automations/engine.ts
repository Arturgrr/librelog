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

export async function runNoteEnhancedAutomations(
  sessionId: string,
): Promise<void> {
  await trigger("note_enhanced", sessionId);
  // The summary's own hashtags became tags of the note.
  await trigger("tagged", sessionId);
}

export function runSpeakersNamedAutomations(sessionId: string): Promise<void> {
  return trigger("speakers_named", sessionId);
}

export function runTaggedAutomations(sessionId: string): Promise<void> {
  return trigger("tagged", sessionId);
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
