import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { ArrowCounterClockwise } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { undoSummaryEdit } from ".";

export function UndoSummaryEditButton({ editId }: { editId: string }) {
  const { t } = useLingui();
  const undo = useMutation({
    mutationFn: () => {
      // A focused editor would keep showing the text this takes back.
      if (document.activeElement instanceof HTMLElement) {
        document.activeElement.blur();
      }
      return undoSummaryEdit(editId);
    },
    onSuccess: (result) => {
      if (result === "undone_except_edits") {
        toast.info(t`Change undone. What you rewrote since was kept.`);
      } else if (result === "nothing_to_undo") {
        toast.info(
          t`You rewrote this since, so there is nothing left to undo.`,
        );
      }
    },
    onError: (error) => {
      console.error("[summary-edits] failed to undo", error);
      toast.error(t`Could not undo the change.`);
    },
  });

  return (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      className="h-6 gap-1 px-2 text-xs"
      disabled={undo.isPending}
      onClick={() => undo.mutate()}
    >
      <ArrowCounterClockwise className="size-3" />
      <Trans>Undo</Trans>
    </Button>
  );
}
