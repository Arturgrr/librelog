import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";

import { commands as store2 } from "@anlg/plugin-store2";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { portableDataFolder } from "~/shared/portable";

export function PortableCopySettings() {
  const folder = portableDataFolder();
  return folder ? <PortableCopy folder={folder} /> : null;
}

function PortableCopy({ folder }: { folder: string }) {
  const { t } = useLingui();
  const forget = useMutation({
    mutationFn: async () => {
      const confirmed = await ask(
        t`The API keys and sign-ins this portable copy saved are deleted from this computer. Your notes and settings stay on the drive.`,
        {
          title: t`Remove keys from this computer?`,
          kind: "warning",
          okLabel: t`Remove`,
          cancelLabel: t`Cancel`,
        },
      );
      if (!confirmed) return;
      const result = await store2.forgetPortableSecrets();
      if (result.status === "error") throw new Error(result.error);
      toast.success(t`Keys removed. Restart Librelog to finish.`);
    },
    onError: (error) => toast.error(error.message),
  });
  return (
    <section className="flex items-start justify-between gap-4">
      <div className="min-w-0 flex-1">
        <h3 className="mb-1 text-sm font-medium">
          <Trans>Portable copy</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Notes, settings, recordings and models are in {folder}. API keys and
            sign-ins are not: Windows keeps them in this computer's Credential
            Manager, so you add them on each computer. Remove them before you
            leave a computer that isn't yours. To update, download the new
            portable version and replace the app's files, keeping the data
            folder.
          </Trans>
        </p>
      </div>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={forget.isPending}
        onClick={() => forget.mutate()}
      >
        <Trans>Remove keys</Trans>
      </Button>
    </section>
  );
}
