import { Trans } from "@lingui/react/macro";
import { useState } from "react";

import { Microphone } from "@anlg/ui/components/icons";

import { DictationDetail } from "./detail";
import { useDictationEntry } from "./queries";

import { DictationStatsStrip } from "~/settings/stats/dictation-section";
import { EmptyState, Page } from "~/shared/ui/page";
import { DeleteDictationsDialog } from "~/sidebar/dictations";
import { useLibrarySelection } from "~/sidebar/library-selection";

export function TabContentDictations() {
  const selectedId = useLibrarySelection((state) => state.dictationId);
  const entry = useDictationEntry(selectedId);
  const [deleting, setDeleting] = useState(false);

  if (!entry) {
    return (
      <Page>
        <EmptyState
          icon={Microphone}
          title={<Trans>Choose a dictation</Trans>}
          description={
            <Trans>
              Each dictation is saved on this computer with the app it went to
              and its text. Your history never leaves this computer.
            </Trans>
          }
        />
        <DictationStatsStrip />
      </Page>
    );
  }

  return (
    <>
      <DictationDetail
        key={entry.id}
        entry={entry}
        onDelete={() => setDeleting(true)}
      />
      <DeleteDictationsDialog
        target={deleting ? [entry] : null}
        onClose={() => setDeleting(false)}
      />
    </>
  );
}
