import { Trans, useLingui } from "@lingui/react/macro";

import { Note, NotePencil, Waveform } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { FloatingChatCTA } from "~/shared/chat-cta";
import { StandardContentWrapper } from "~/shared/main";
import { EmptyState } from "~/shared/ui/page";
import { useNewNote, useNewNoteAndListen } from "~/shared/useNewNote";

/** Beside the list of notes, while none is open. */
export function TabContentNotes() {
  const { t } = useLingui();
  const newNote = useNewNote();
  const record = useNewNoteAndListen();
  return (
    <StandardContentWrapper floatingButton={<FloatingChatCTA />}>
      <div
        data-tauri-drag-region
        className="flex h-full items-center justify-center"
      >
        <EmptyState
          icon={Note}
          title={t`Choose a note`}
          description={t`Open one from the list, or start another.`}
        >
          <Button variant="outline" onClick={newNote}>
            <NotePencil size={14} />
            <Trans>New note</Trans>
          </Button>
          <Button onClick={record}>
            <Waveform size={14} />
            <Trans>Record a meeting</Trans>
          </Button>
        </EmptyState>
      </div>
    </StandardContentWrapper>
  );
}
