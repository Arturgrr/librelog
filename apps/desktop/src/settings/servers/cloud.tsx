import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import {
  type CheckoutSession,
  type CloudPlan,
  commands,
  type MinutePack,
  type Plan,
  type PlanLimits,
  type Subscription,
  type UsageKind,
} from "@anlg/plugin-server";
import { CreditCard } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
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
  useServerMutation,
} from "./api";
import { Meter, ServerSection, StatusBadge } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SettingRow } from "~/settings/setting-row";

/** What waits for the person's CPF or CNPJ and opens the payment page. */
type Purchase =
  | { kind: "plan"; plan: Plan; label: string }
  | { kind: "minutes"; packId: string; label: string };

/** 11 digits for a CPF, 14 for a CNPJ. */
export function isTaxId(value: string) {
  return [11, 14].includes(value.replace(/\D/g, "").length);
}

function money(cents: number, currency: string) {
  return (cents / 100).toLocaleString(undefined, {
    style: "currency",
    currency,
  });
}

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
  const plans = useServerGet<CloudPlan[]>(cloud?.id, "/v1/cloud/plans");
  const packs = useServerGet<MinutePack[]>(cloud?.id, "/v1/cloud/minute-packs");
  const [purchase, setPurchase] = useState<Purchase | null>(null);
  const pay = useMutation({
    mutationFn: async ({
      target,
      taxId,
    }: {
      target: Purchase | "open-charge";
      taxId: string | null;
    }) => {
      const [path, body] =
        target === "open-charge"
          ? ["/v1/cloud/portal", {}]
          : target.kind === "plan"
            ? ["/v1/cloud/checkout", { plan: target.plan, taxId }]
            : ["/v1/cloud/minutes", { packId: target.packId, taxId }];
      const session = await serverRequest<CheckoutSession>(
        cloud!.id,
        "POST",
        path as string,
        body,
      );
      await opener.openUrl(session.url, null);
    },
    onSuccess: () => {
      setPurchase(null);
      toast.success(t`The payment page is open in your browser.`);
      void queryClient.invalidateQueries({ queryKey: ["servers", cloud?.id] });
    },
    onError: (error) => toast.error(error.message),
  });
  const cancel = useServerMutation<void>(
    cloud?.id,
    () => ({ method: "POST", path: "/v1/cloud/cancel", body: {} }),
    { success: t`Your plan will not renew.` },
  );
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
            Sync, process on GPUs, publish links and connect agents without
            running a server. Data stays in Brazil. It needs a paid plan; the
            app itself stays free without it.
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
    ({ personal: t`Personal`, team: t`Team` })[plan];
  const features = (limits: PlanLimits) => [
    formatBytes(limits.storageBytes),
    t`${Math.round(limits.gpuMinutes / 60)} h of processing a month`,
    t`${limits.devices} devices`,
    limits.teamMembers > 1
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

      {sub && (
        <StandingNotice
          subscription={sub}
          paying={pay.isPending}
          onPay={() => pay.mutate({ target: "open-charge", taxId: null })}
        />
      )}

      {sub?.coveredBy && (
        <p className="border-border rounded-md border p-3 text-sm">
          <Trans>
            {sub.coveredBy} pays for your access to the team's spaces. A plan of
            your own is only needed to sync your personal notes.
          </Trans>
        </p>
      )}

      <ServerSection
        title={<Trans>Plan</Trans>}
        description={
          <Trans>
            Billed monthly by Pix, boleto or card. Payment opens in your
            browser.
          </Trans>
        }
      >
        <div className="grid gap-3 sm:grid-cols-2">
          {(plans.data ?? []).map(({ plan, limits, priceCents, currency }) => {
            const current = sub?.plan === plan && sub.status !== "canceled";
            return (
              <div
                key={plan}
                className={cn([
                  "border-border flex flex-col gap-2 rounded-md border p-3",
                  current && "border-foreground",
                ])}
              >
                <span className="text-sm font-medium">{planName(plan)}</span>
                <span className="text-sm">
                  {priceCents == null ? (
                    <span className="text-muted-foreground">
                      <Trans>Price not set yet</Trans>
                    </span>
                  ) : (
                    <Trans>{money(priceCents, currency)} a month</Trans>
                  )}
                </span>
                <ul className="text-muted-foreground flex flex-col gap-1 text-xs">
                  {features(limits).map((feature) => (
                    <li key={feature}>{feature}</li>
                  ))}
                </ul>
                <div className="mt-auto pt-2">
                  {current && sub.status === "active" ? (
                    <StatusBadge tone="ok">
                      <Trans>Current plan</Trans>
                    </StatusBadge>
                  ) : current && sub.status === "pending" ? (
                    <StatusBadge tone="warn">
                      <Trans>Waiting for payment</Trans>
                    </StatusBadge>
                  ) : current ? null : (
                    <Button
                      variant={sub?.access === "none" ? "default" : "outline"}
                      size="sm"
                      disabled={priceCents == null || pay.isPending}
                      onClick={() =>
                        setPurchase({
                          kind: "plan",
                          plan,
                          label: planName(plan),
                        })
                      }
                    >
                      {sub?.access === "none" ? (
                        <Trans>Subscribe</Trans>
                      ) : (
                        <Trans>Change to this plan</Trans>
                      )}
                    </Button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </ServerSection>

      {sub?.limits && <Usage subscription={sub} limits={sub.limits} />}

      {sub?.access === "full" && (packs.data ?? []).length > 0 && (
        <ServerSection
          title={<Trans>Extra processing minutes</Trans>}
          description={
            <Trans>
              Bought once, on top of the plan, and valid until the end of the
              month.
            </Trans>
          }
        >
          <div className="flex flex-wrap gap-2">
            {packs.data!.map((pack) => {
              const price = money(pack.priceCents, pack.currency);
              const label = t`${pack.minutes} minutes`;
              return (
                <Button
                  key={pack.id}
                  variant="outline"
                  disabled={pay.isPending}
                  onClick={() =>
                    setPurchase({ kind: "minutes", packId: pack.id, label })
                  }
                >
                  {label} · {price}
                </Button>
              );
            })}
          </div>
        </ServerSection>
      )}

      <ServerSection title={<Trans>Billing</Trans>}>
        {sub?.plan && sub.currentPeriodEnd && (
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
            {() =>
              sub.cancelAtPeriodEnd ? null : (
                <Button
                  variant="outline"
                  disabled={cancel.isPending}
                  onClick={async () => {
                    if (
                      await ask(
                        t`Stop renewing your plan? It works until the end of the period you paid for, and then you have some days to download your data.`,
                        { kind: "warning" },
                      )
                    )
                      cancel.mutate();
                  }}
                >
                  <Trans>Cancel plan</Trans>
                </Button>
              )
            }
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

      {purchase && (
        <PurchaseDialog
          purchase={purchase}
          paying={pay.isPending}
          onPay={(taxId) => pay.mutate({ target: purchase, taxId })}
          onClose={() => setPurchase(null)}
        />
      )}
    </div>
  );
}

/** What stops working, until when, and how to put it right. */
function StandingNotice({
  subscription: sub,
  paying,
  onPay,
}: {
  subscription: Subscription;
  paying: boolean;
  onPay: () => void;
}) {
  if (sub.access === "full") return null;
  const waiting = sub.status === "pending" || sub.status === "past_due";
  return (
    <div
      role="status"
      className="border-border flex items-center justify-between gap-4 rounded-md border border-amber-500/50 bg-amber-500/10 p-3"
    >
      <p className="text-sm">
        {sub.access === "read_only" && sub.status === "canceled" ? (
          <Trans>
            Your plan ended. Until {formatDate(sub.graceUntil)} you can still
            open and download everything. To keep using it, choose a plan below.
          </Trans>
        ) : sub.access === "read_only" ? (
          <Trans>
            Your plan is not paid. Until {formatDate(sub.graceUntil)} you can
            still open and download everything, but nothing new is sent or
            processed.
          </Trans>
        ) : sub.status === "pending" ? (
          <Trans>
            Your plan starts as soon as the payment is confirmed. Pix and card
            take a moment, boleto up to 3 working days.
          </Trans>
        ) : (
          <Trans>
            Choose a plan to use Librelog Cloud. Without one, nothing is synced
            or processed.
          </Trans>
        )}
      </p>
      {waiting && (
        <Button size="sm" disabled={paying} onClick={onPay}>
          <CreditCard className="size-3.5" />
          <Trans>Pay now</Trans>
        </Button>
      )}
    </div>
  );
}

function Usage({
  subscription: { usage, warnings, extraGpuMinutes },
  limits,
}: {
  subscription: Subscription;
  limits: PlanLimits;
}) {
  const { t } = useLingui();
  const minutes = limits.gpuMinutes + extraGpuMinutes;
  const names: Record<UsageKind, string> = {
    storage: t`Storage`,
    gpu_minutes: t`Processing minutes`,
    devices: t`Devices`,
    publications: t`Published links`,
  };
  return (
    <ServerSection title={<Trans>Usage this month</Trans>}>
      {warnings.map(({ kind, used, limit }) => {
        const percent = Math.round((used / Math.max(limit, 1)) * 100);
        return (
          <p
            key={kind}
            role="status"
            className="text-xs text-amber-700 dark:text-amber-400"
          >
            {used >= limit ? (
              <Trans>{names[kind]}: you reached your plan's limit.</Trans>
            ) : (
              <Trans>
                {names[kind]}: {percent}% of your plan is used.
              </Trans>
            )}
          </p>
        );
      })}
      <UsageRow
        title={names.storage}
        value={usage.storageBytes}
        max={limits.storageBytes}
        label={`${formatBytes(usage.storageBytes)} / ${formatBytes(limits.storageBytes)}`}
      />
      <UsageRow
        title={names.gpu_minutes}
        value={usage.gpuMinutes}
        max={minutes}
        label={
          extraGpuMinutes > 0
            ? t`${usage.gpuMinutes} of ${minutes} min, ${extraGpuMinutes} of them extra`
            : t`${usage.gpuMinutes} of ${minutes} min`
        }
      />
      <UsageRow
        title={names.devices}
        value={usage.devices}
        max={limits.devices}
        label={`${usage.devices} / ${limits.devices}`}
      />
      <UsageRow
        title={names.publications}
        value={usage.publications}
        max={limits.publications}
        label={`${usage.publications} / ${limits.publications}`}
      />
    </ServerSection>
  );
}

function PurchaseDialog({
  purchase,
  paying,
  onPay,
  onClose,
}: {
  purchase: Purchase;
  paying: boolean;
  onPay: (taxId: string | null) => void;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const [taxId, setTaxId] = useState("");
  // Asked every time but needed once: the payment service keeps it.
  const valid = taxId.trim() === "" || isTaxId(taxId);
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-sm">
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (valid) onPay(taxId.trim() || null);
          }}
        >
          <DialogHeader>
            <DialogTitle>{purchase.label}</DialogTitle>
            <DialogDescription>
              <Trans>
                Asaas, our payment service, needs your CPF or CNPJ to charge
                you. If you already gave it before, leave it empty.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          <Input
            autoFocus
            inputMode="numeric"
            aria-label={t`CPF or CNPJ`}
            placeholder={t`CPF or CNPJ`}
            value={taxId}
            onChange={(event) => setTaxId(event.target.value)}
          />
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={onClose}>
              <Trans>Cancel</Trans>
            </Button>
            <Button type="submit" disabled={!valid || paying}>
              <Trans>Continue to payment</Trans>
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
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
