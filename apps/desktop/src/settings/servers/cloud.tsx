import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import {
  commands,
  type CheckoutSession,
  type Plan,
  type PlanLimits,
  type Subscription,
} from "@anlg/plugin-server";
import { CreditCard } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { AddServerDialog } from "./add-server";
import {
  CONNECTIONS_KEY,
  formatBytes,
  formatDate,
  serverRequest,
  unwrap,
  useConnections,
  useServerGet,
} from "./api";
import { Meter, ServerSection, StatusBadge } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SettingRow } from "~/settings/setting-row";

export function SettingsCloud() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { data: connections = [] } = useConnections();
  const [adding, setAdding] = useState<null | "choose" | "self" | "cloud">(
    null,
  );
  const cloud = connections.find((connection) => connection.kind === "cloud");
  const subscription = useServerGet<Subscription>(
    cloud?.id,
    "/v1/cloud/subscription",
  );
  const plans = useServerGet<{ plan: Plan; limits: PlanLimits }[]>(
    cloud?.id,
    "/v1/cloud/plans",
  );
  const openSession = useMutation({
    mutationFn: async (target: { plan: Plan } | "portal") => {
      const session = await serverRequest<CheckoutSession>(
        cloud!.id,
        "POST",
        target === "portal" ? "/v1/cloud/portal" : "/v1/cloud/checkout",
        target === "portal" ? {} : target,
      );
      await opener.openUrl(session.url, null);
    },
    onError: (error) => toast.error(error.message),
  });
  const signOut = useMutation({
    mutationFn: async () => unwrap(await commands.disconnect(cloud!.id)),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY }),
    onError: (error) => toast.error(error.message),
  });
  const deleteAccount = useMutation({
    mutationFn: async () => {
      await serverRequest(cloud!.id, "DELETE", `/v1/users/${cloud!.user.id}`);
      await unwrap(await commands.disconnect(cloud!.id));
    },
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY }),
    onError: (error) => toast.error(error.message),
  });

  if (!cloud) {
    return (
      <div className="flex flex-col gap-6">
        <SettingsPageTitle title="Librelog Cloud" />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Sync, process on GPUs and publish links without running a server.
            Data stays in Brazil, end-to-end encrypted by default.
          </Trans>
        </p>
        <Button className="self-start" onClick={() => setAdding("cloud")}>
          <Trans>Sign in to Librelog Cloud</Trans>
        </Button>
        <AddServerDialog
          step={adding}
          onStep={setAdding}
          onPaired={() => setAdding(null)}
        />
      </div>
    );
  }

  const sub = subscription.data;
  const planName = (plan: Plan) =>
    ({ free: t`Free`, personal: t`Personal`, team: t`Team` })[plan];
  const features = (limits: PlanLimits) => [
    formatBytes(limits.storageBytes),
    limits.gpuMinutes > 0
      ? t`${Math.round(limits.gpuMinutes / 60)} h of GPU a month`
      : t`No GPU`,
    t`${limits.devices} devices`,
    limits.teamMembers > 0
      ? t`Team spaces up to ${limits.teamMembers} people`
      : t`Personal space only`,
    ...(limits.customDomain ? [t`Your own domain and brand`] : []),
  ];

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title="Librelog Cloud" />

      <div className="flex items-center gap-3">
        <span className="bg-layer-2 flex size-9 items-center justify-center rounded-full text-sm font-medium">
          {cloud.user.name.slice(0, 1).toUpperCase()}
        </span>
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="text-sm font-medium">{cloud.user.name}</span>
          <span className="text-muted-foreground text-xs">
            {cloud.user.email} ·{" "}
            <Trans>account since {formatDate(cloud.user.createdAt)}</Trans>
          </span>
        </div>
        <Button variant="ghost" onClick={() => signOut.mutate()}>
          <Trans>Sign out</Trans>
        </Button>
      </div>

      <ServerSection
        title={<Trans>Plan</Trans>}
        description={
          <Trans>
            Plan prices are still being set. Payment opens in your browser and
            comes back to the app.
          </Trans>
        }
      >
        <div className="grid gap-3 sm:grid-cols-3">
          {(plans.data ?? []).map(({ plan, limits }) => (
            <div
              key={plan}
              className={cn([
                "border-border flex flex-col gap-2 rounded-md border p-3",
                sub?.plan === plan && "border-foreground",
              ])}
            >
              <span className="text-sm font-medium">{planName(plan)}</span>
              <ul className="text-muted-foreground flex flex-col gap-1 text-xs">
                {features(limits).map((feature) => (
                  <li key={feature}>{feature}</li>
                ))}
              </ul>
              <div className="mt-auto pt-2">
                {sub?.plan === plan ? (
                  <StatusBadge tone="ok">
                    <Trans>Current plan</Trans>
                  </StatusBadge>
                ) : plan === "free" ? null : (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={openSession.isPending}
                    onClick={() => openSession.mutate({ plan })}
                  >
                    <Trans>Change</Trans>
                  </Button>
                )}
              </div>
            </div>
          ))}
        </div>
      </ServerSection>

      {sub && (
        <ServerSection title={<Trans>Usage this month</Trans>}>
          <UsageRow
            title={<Trans>Storage</Trans>}
            value={sub.usage.storageBytes}
            max={sub.limits.storageBytes}
            label={`${formatBytes(sub.usage.storageBytes)} / ${formatBytes(sub.limits.storageBytes)}`}
          />
          <UsageRow
            title="GPU"
            value={sub.usage.gpuMinutes}
            max={sub.limits.gpuMinutes}
            label={t`${sub.usage.gpuMinutes} of ${sub.limits.gpuMinutes} min`}
          />
          <UsageRow
            title={<Trans>Devices</Trans>}
            value={sub.usage.devices}
            max={sub.limits.devices}
            label={`${sub.usage.devices} / ${sub.limits.devices}`}
          />
          <UsageRow
            title={<Trans>Published links</Trans>}
            value={sub.usage.publications}
            max={sub.limits.publications}
            label={`${sub.usage.publications} / ${sub.limits.publications}`}
          />
        </ServerSection>
      )}

      <ServerSection title={<Trans>Billing</Trans>}>
        {sub?.currentPeriodEnd && (
          <SettingRow
            title={
              sub.cancelAtPeriodEnd ? (
                <Trans>Plan ends</Trans>
              ) : (
                <Trans>Next charge</Trans>
              )
            }
            description={formatDate(sub.currentPeriodEnd)}
            controlWidth="content"
          >
            {() => (
              <Button
                variant="outline"
                onClick={() => openSession.mutate("portal")}
              >
                <CreditCard className="size-3.5" />
                <Trans>Manage payment</Trans>
              </Button>
            )}
          </SettingRow>
        )}
        <SettingRow
          title={<Trans>Delete account</Trans>}
          description={
            <Trans>
              Deletes the account and all its data in the Cloud. Notes stay on
              this computer.
            </Trans>
          }
          controlWidth="content"
        >
          {() => (
            <Button
              variant="destructive"
              disabled={deleteAccount.isPending}
              onClick={async () => {
                if (
                  await ask(
                    t`Delete your Librelog Cloud account and all its data? This cannot be undone.`,
                    { kind: "warning" },
                  )
                )
                  deleteAccount.mutate();
              }}
            >
              <Trans>Delete account</Trans>
            </Button>
          )}
        </SettingRow>
      </ServerSection>
    </div>
  );
}

function UsageRow({
  title,
  value,
  max,
  label,
}: {
  title: React.ReactNode;
  value: number;
  max: number;
  label: string;
}) {
  return (
    <SettingRow title={title}>
      {() => (
        <div className="flex w-full flex-col gap-1">
          <Meter value={value} max={max} />
          <span className="text-muted-foreground text-xs">{label}</span>
        </div>
      )}
    </SettingRow>
  );
}
