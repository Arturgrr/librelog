import {
  commands as hooksCommands,
  type HookContext,
  type HookTrigger,
} from "@anlg/plugin-hooks";

import { isAppStoreBuild } from "~/shared/app-store";

/**
 * Starts the command set in Settings › Agents and integrations › Hooks for `trigger`
 * without waiting for it. The plugin runs nothing while hooks are off, and
 * isn't in App Store builds.
 */
export function runUserHook(trigger: HookTrigger, context: HookContext = {}) {
  if (isAppStoreBuild()) return;
  void hooksCommands
    .runHook(trigger, context)
    .then((result) => {
      if (result.status === "error") {
        console.error(`[hooks] ${trigger} failed:`, result.error);
      }
    })
    .catch((error: unknown) => {
      console.error(`[hooks] ${trigger} failed:`, error);
    });
}
