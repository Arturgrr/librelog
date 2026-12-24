import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useDictationStatus } from "~/dictation/state";

// Records one shortcut at a time into `slot`. While recording, every global
// shortcut is released so the keys reach the page; a validation result that
// arrives after the recording ended is dropped.
export function useShortcutRecorder<Slot>({
  validate,
  persist,
}: {
  validate: (value: string, slot: Slot) => Promise<string | null>;
  persist: (value: string, slot: Slot) => Promise<void>;
}) {
  const [editing, setEditing] = useState<Slot | null>(null);
  const attempt = useRef(0);
  const persisting = useRef(false);
  const save = useMutation({
    mutationFn: async ({
      value,
      slot,
      token,
    }: {
      value: string;
      slot: Slot;
      token: number;
    }) => {
      const problem = await validate(value, slot);
      if (token !== attempt.current) return;
      if (problem) throw new Error(problem);
      persisting.current = true;
      try {
        await persist(value, slot);
      } finally {
        persisting.current = false;
      }
    },
    onSuccess: (_, { token }) => {
      if (token === attempt.current) finish();
    },
  });

  function start(slot: Slot) {
    attempt.current += 1;
    save.reset();
    useDictationStatus.setState({ capturingShortcut: true });
    setEditing(slot);
  }

  function finish() {
    if (persisting.current) return;
    attempt.current += 1;
    setEditing(null);
    useDictationStatus.setState({ capturingShortcut: false });
    save.reset();
  }

  useMountEffect(() => () => {
    attempt.current += 1;
    useDictationStatus.setState({ capturingShortcut: false });
  });

  return {
    editing,
    start,
    finish,
    saving: save.isPending,
    error: save.error,
    save: (value: string, slot: Slot) =>
      save.mutate({ value, slot, token: attempt.current }),
    input: () => {
      if (!save.isPending) save.reset();
    },
  };
}
