import { Trans, useLingui } from "@lingui/react/macro";
import { save } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands as fs } from "@anlg/plugin-fs2";
import { Copy, DownloadSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { toast } from "@anlg/ui/components/ui/toast";

import { copyText } from "~/settings/developers/clipboard";

/** Shows a recovery key and asks the person to confirm they kept it. */
export function RecoveryKeyDialog({
  recoveryKey,
  firstTime,
  onClose,
}: {
  recoveryKey: string | null;
  firstTime: boolean;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const [kept, setKept] = useState(!firstTime);

  return (
    <Dialog
      open={recoveryKey !== null}
      onOpenChange={(open) => {
        if (!open && kept) onClose();
      }}
    >
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            {firstTime ? (
              <Trans>Keep your recovery key</Trans>
            ) : (
              <Trans>Your recovery key</Trans>
            )}
          </DialogTitle>
          <DialogDescription>
            <Trans>
              It is the only way to open your encrypted notes if you lose every
              device. The Librelog team cannot recover it.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <div className="bg-layer-2 rounded-md p-3 text-center font-mono text-sm break-all select-all">
          {recoveryKey}
        </div>
        <div className="flex gap-2">
          <Button
            variant="outline"
            onClick={() =>
              void copyText(recoveryKey ?? "", t`Recovery key copied`)
            }
          >
            <Copy className="size-3.5" />
            <Trans>Copy</Trans>
          </Button>
          <Button
            variant="outline"
            onClick={async () => {
              const path = await save({
                defaultPath: "librelog-recovery-key.txt",
              });
              if (!path || !recoveryKey) return;
              const result = await fs.writeTextFile(path, `${recoveryKey}\n`);
              if (result.status === "error") toast.error(result.error);
              else toast.success(t`Recovery key saved`);
            }}
          >
            <DownloadSimple className="size-3.5" />
            <Trans>Save as file</Trans>
          </Button>
        </div>
        {firstTime && (
          <label className="flex items-center gap-2 text-sm">
            <Checkbox
              checked={kept}
              onCheckedChange={(value) => setKept(value === true)}
            />
            <Trans>I kept the key somewhere safe</Trans>
          </label>
        )}
        <DialogFooter>
          <Button disabled={!kept} onClick={onClose}>
            <Trans>Done</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
