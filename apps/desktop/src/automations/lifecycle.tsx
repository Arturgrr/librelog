import { useRef } from "react";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { startAutomationExecutor } from "./executor";

import { useLanguageModel } from "~/ai/hooks";

/**
 * Runs the automations while the app is open, with the selected AI model: those
 * a note sets off, scheduled digests, and the automatic updates of the agent
 * profile and the knowledge base.
 */
export function AutomationsLifecycle() {
  const model = useLanguageModel();
  const modelRef = useRef(model);
  modelRef.current = model;

  useMountEffect(() => startAutomationExecutor(() => modelRef.current));

  return null;
}
