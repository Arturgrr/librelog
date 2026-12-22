import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import type { Connection } from "@anlg/plugin-server";
import { CaretRight, Cloud, HardDrive, Plus } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { AddServerDialog } from "./add-server";
import { hostOf, timeAgo, useConnections } from "./api";
import { ServerDetail } from "./detail";
import { StatusBadge } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { docsUrl } from "~/shared/links";

const INSTALL_GUIDE_URL = docsUrl("server/self-hosting");
const PLANS_URL = docsUrl("server/cloud");

export function SettingsServers() {
  const { t } = useLingui();
  const { data: connections = [], isLoading } = useConnections();
  const [openId, setOpenId] = useState<string | null>(null);
  const [adding, setAdding] = useState<null | "choose" | "self" | "cloud">(
    null,
  );

  const open = connections.find((connection) => connection.id === openId);
  if (open) {
    return <ServerDetail connection={open} onBack={() => setOpenId(null)} />;
  }

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-2">
        <SettingsPageTitle title={<Trans>Servers</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Sync, process and share using your own server or Librelog Cloud.
            Without a server, everything keeps working on this computer.
          </Trans>
        </p>
      </div>

      {!isLoading && connections.length === 0 ? (
        <div className="grid gap-3 sm:grid-cols-2">
          <ChoiceCard
            icon={<HardDrive className="size-6" />}
            title={t`My server`}
            body={t`Run librelog-server on a VPS, homelab or Coolify. You control the data and the models.`}
            action={
              <Button variant="outline" onClick={() => setAdding("self")}>
                <Trans>Connect server</Trans>
              </Button>
            }
            link={t`How to install`}
            onLink={() => void opener.openUrl(INSTALL_GUIDE_URL, null)}
          />
          <ChoiceCard
            icon={<Cloud className="size-6" />}
            title="Librelog Cloud"
            body={t`Nothing to install: sync, processing and agents ready to use, by subscription. Data stays in Brazil.`}
            action={
              <Button onClick={() => setAdding("cloud")}>
                <Trans>Sign in to Librelog Cloud</Trans>
              </Button>
            }
            link={t`See plans`}
            onLink={() => void opener.openUrl(PLANS_URL, null)}
          />
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          <div className="flex items-center justify-between gap-3">
            <span className="text-muted-foreground text-sm">
              {connections.length === 1
                ? t`1 server`
                : t`${connections.length} servers`}
            </span>
            <Button onClick={() => setAdding("choose")}>
              <Plus className="size-3.5" />
              <Trans>Add server</Trans>
            </Button>
          </div>
          <ul className="border-border divide-border divide-y rounded-md border">
            {connections.map((connection) => (
              <ServerRow
                key={connection.id}
                connection={connection}
                onOpen={() => setOpenId(connection.id)}
              />
            ))}
          </ul>
        </div>
      )}

      <AddServerDialog
        step={adding}
        onStep={setAdding}
        onPaired={(connection) => {
          setAdding(null);
          setOpenId(connection.id);
        }}
      />
    </div>
  );
}

function ChoiceCard({
  icon,
  title,
  body,
  action,
  link,
  onLink,
}: {
  icon: React.ReactNode;
  title: string;
  body: string;
  action: React.ReactNode;
  link: string;
  onLink: () => void;
}) {
  return (
    <div className="border-border flex flex-col items-start gap-3 rounded-md border p-4">
      {icon}
      <div className="flex flex-col gap-1">
        <h3 className="text-sm font-medium">{title}</h3>
        <p className="text-muted-foreground text-xs">{body}</p>
      </div>
      <div className="mt-auto flex items-center gap-3">
        {action}
        <Button variant="link" size="sm" onClick={onLink}>
          {link}
        </Button>
      </div>
    </div>
  );
}

function ServerRow({
  connection,
  onOpen,
}: {
  connection: Connection;
  onOpen: () => void;
}) {
  const { t } = useLingui();
  const Icon = connection.kind === "cloud" ? Cloud : HardDrive;
  return (
    <li>
      <button
        type="button"
        onClick={onOpen}
        className="hover:bg-hover flex w-full items-center gap-3 px-3 py-2.5 text-left"
      >
        <Icon className="text-muted-foreground size-5 shrink-0" />
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">
            {connection.name}
          </span>
          <span className="text-muted-foreground truncate text-xs">
            {hostOf(connection)} ·{" "}
            {connection.kind === "cloud" ? "Librelog Cloud" : t`self-hosted`}
          </span>
        </div>
        {connection.lastError ? (
          <StatusBadge tone="warn">
            <Trans>Sync failed</Trans>
          </StatusBadge>
        ) : (
          <StatusBadge tone="ok">
            <Trans>Connected</Trans>
          </StatusBadge>
        )}
        <span className="text-muted-foreground text-xs">
          {connection.personal === false
            ? t`company`
            : connection.spaceId
              ? t`synced ${timeAgo(connection.lastSyncAt)}`
              : t`not syncing`}
        </span>
        <CaretRight className="text-muted-foreground size-3.5" />
      </button>
    </li>
  );
}
