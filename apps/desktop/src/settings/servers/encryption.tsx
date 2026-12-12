import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { commands } from "@anlg/plugin-server";
import { Key } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";
import { toast } from "@anlg/ui/components/ui/toast";

import { serverRequest, unwrap } from "./api";
import { RecoveryKeyDialog } from "./recovery-key";
import { useAllSpaces } from "./spaces";
import { DataTable, ServerSection, StatusBadge } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SettingRow } from "~/settings/setting-row";

export function SettingsEncryption() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { connections, spaces } = useAllSpaces();
  const [shown, setShown] = useState<string | null>(null);
  const withKey = connections.filter((connection) => connection.encrypted);
  const reveal = useMutation({
    mutationFn: async (connectionId: string) =>
      unwrap(await commands.recoveryKey(connectionId)),
    onSuccess: (code) => {
      if (code) setShown(code);
      else toast.error(t`This device has no recovery key saved.`);
    },
    onError: (error) => toast.error(error.message),
  });
  const setProcessing = useMutation({
    mutationFn: (value: {
      connectionId: string;
      spaceId: string;
      allowed: boolean;
    }) =>
      serverRequest(
        value.connectionId,
        "PATCH",
        `/v1/spaces/${value.spaceId}`,
        {
          name: null,
          processingAllowed: value.allowed,
          ownerUserId: null,
        },
      ),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["servers"] }),
    onError: (error) => toast.error(error.message),
  });

  return (
    <div className="flex flex-col gap-8">
      <div className="flex flex-col gap-2">
        <SettingsPageTitle title={<Trans>Encryption</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Encrypted spaces keep only ciphertext on the server. Only you have
            the key.
          </Trans>
        </p>
      </div>

      <ServerSection title={<Trans>Recovery key</Trans>}>
        {withKey.length === 0 ? (
          <p className="text-muted-foreground text-sm">
            <Trans>
              You get a recovery key when this computer first syncs with an
              encrypted space.
            </Trans>
          </p>
        ) : (
          withKey.map((connection) => (
            <SettingRow
              key={connection.id}
              title={
                withKey.length > 1 ? (
                  <Trans>Recovery key for {connection.name}</Trans>
                ) : (
                  <Trans>Recovery key saved</Trans>
                )
              }
              description={
                <Trans>
                  Without it, if you lose every device, encrypted notes do not
                  come back.
                </Trans>
              }
              controlWidth="content"
            >
              {() => (
                <Button
                  variant="outline"
                  onClick={() => reveal.mutate(connection.id)}
                >
                  <Key className="size-3.5" />
                  <Trans>Show key</Trans>
                </Button>
              )}
            </SettingRow>
          ))
        )}
      </ServerSection>

      <ServerSection
        title={<Trans>Spaces</Trans>}
        description={
          <Trans>
            Processing on the server lets it transcribe, summarize and index an
            encrypted space. Readable content exists only while each task runs.
          </Trans>
        }
      >
        <DataTable
          head={[t`Space`, t`Server`, t`Encryption`, t`Process on the server`]}
          empty={<Trans>No spaces yet.</Trans>}
          rows={spaces.map(({ connection, space }) => ({
            key: space.id,
            cells: [
              <span className="font-medium">{space.name}</span>,
              connection.name,
              space.encrypted ? (
                <StatusBadge tone="ok">
                  <Trans>End to end</Trans>
                </StatusBadge>
              ) : (
                <StatusBadge tone="neutral">
                  <Trans>Off</Trans>
                </StatusBadge>
              ),
              space.encrypted ? (
                <Switch
                  aria-label={t`Process ${space.name} on the server`}
                  checked={space.processingAllowed}
                  disabled={space.role !== "owner"}
                  onCheckedChange={(allowed) =>
                    setProcessing.mutate({
                      connectionId: connection.id,
                      spaceId: space.id,
                      allowed,
                    })
                  }
                />
              ) : (
                <span className="text-muted-foreground text-xs">
                  {connection.kind === "cloud" ? (
                    <Trans>Always</Trans>
                  ) : (
                    <Trans>Always (your server)</Trans>
                  )}
                </span>
              ),
            ],
          }))}
        />
      </ServerSection>

      <RecoveryKeyDialog
        recoveryKey={shown}
        firstTime={false}
        onClose={() => setShown(null)}
      />
    </div>
  );
}
