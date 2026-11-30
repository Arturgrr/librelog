import { useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";

import { Shield, ShieldCheck } from "@anlg/ui/components/icons";
import { DropdownMenuItem } from "@anlg/ui/components/ui/dropdown-menu";
import { toast } from "@anlg/ui/components/ui/toast";

import { useAudioPlayer } from "~/audio-player";
import { isSessionAudioIdle } from "~/services/audio-retention";
import { updateSession, useSession } from "~/session/queries";
import { deleteSessionAudioWhenIdle } from "~/session/sensitive";

/**
 * Marks a meeting sensitive, or not: a sensitive meeting keeps no audio and
 * is hidden from agents, the CLI and MCP.
 */
export function SensitiveNote({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const session = useSession(sessionId);
  const sensitive = session?.sensitive === true;
  const { audioExists, deleteRecording } = useAudioPlayer();
  const toggle = useMutation({
    mutationFn: async () => {
      if (sensitive) {
        await updateSession(sessionId, { sensitive: false });
        return;
      }
      const confirmed = await ask(
        t`Agents, the Librelog CLI and MCP won't see this meeting, and its recording is deleted now and not kept from now on. Its notes and transcript stay.`,
        {
          title: t`Mark this meeting sensitive?`,
          kind: "warning",
          okLabel: t`Mark sensitive`,
          cancelLabel: t`Cancel`,
        },
      );
      if (!confirmed) return;
      await updateSession(sessionId, { sensitive: true });
      if (!isSessionAudioIdle(sessionId)) {
        toast.info(t`The recording is deleted once this meeting stops.`);
        await deleteSessionAudioWhenIdle(sessionId);
      } else if (audioExists) {
        await deleteRecording();
      }
    },
    onError: (error) => {
      console.error("[session] failed to change sensitivity", error);
      toast.error(t`Could not change whether this meeting is sensitive.`);
    },
  });

  return (
    <DropdownMenuItem
      onClick={(event) => {
        event.preventDefault();
        toggle.mutate();
      }}
      disabled={toggle.isPending || session == null}
      className="cursor-pointer"
    >
      {sensitive ? <ShieldCheck /> : <Shield />}
      <span>{sensitive ? t`Unmark Sensitive` : t`Mark Sensitive`}</span>
    </DropdownMenuItem>
  );
}
