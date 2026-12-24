import { Trans, useLingui } from "@lingui/react/macro";

import { X } from "@anlg/ui/components/icons";

import { keepSummaryEdit } from ".";
import { UndoSummaryEditButton } from "./undo-button";

/** Says the chat changed the summary below, whose new text is highlighted. */
export function SummaryEditNotice({ editId }: { editId: string }) {
  const { t } = useLingui();
  return (
    <div
      role="status"
      className="text-muted-foreground mb-2 flex items-center gap-2 text-xs"
    >
      <span className="min-w-0 flex-1">
        <Trans>The chat changed this summary.</Trans>
      </span>
      <UndoSummaryEditButton editId={editId} />
      <button
        type="button"
        aria-label={t`Keep the change`}
        title={t`Keep the change`}
        onClick={() =>
          void keepSummaryEdit(editId).catch((error) =>
            console.error("[summary-edits] failed to keep the change", error),
          )
        }
        className="hover:bg-hover hover:text-foreground rounded-xs p-1"
      >
        <X className="size-3" />
      </button>
    </div>
  );
}
