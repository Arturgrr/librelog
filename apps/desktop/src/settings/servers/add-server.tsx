import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { hostname } from "@tauri-apps/plugin-os";

import { commands, type Connection } from "@anlg/plugin-server";
import { CheckCircle, Cloud, HardDrive } from "@anlg/ui/components/icons";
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
import { cn } from "@anlg/utils";

import { CLOUD_URL, CONNECTIONS_KEY, unwrap } from "./api";

type Step = null | "choose" | "self" | "cloud";

export function AddServerDialog({
  step,
  onStep,
  onPaired,
}: {
  step: Step;
  onStep: (step: Step) => void;
  onPaired: (connection: Connection) => void;
}) {
  return (
    <Dialog
      open={step !== null}
      onOpenChange={(open) => {
        if (!open) onStep(null);
      }}
    >
      <DialogContent className="max-w-md">
        {step === "choose" && <ChooseStep onStep={onStep} />}
        {step === "self" && (
          <PairStep onBack={() => onStep("choose")} onPaired={onPaired} />
        )}
        {step === "cloud" && (
          <CloudStep onBack={() => onStep("choose")} onPaired={onPaired} />
        )}
      </DialogContent>
    </Dialog>
  );
}

function ChooseStep({ onStep }: { onStep: (step: Step) => void }) {
  const { t } = useLingui();
  return (
    <>
      <DialogHeader>
        <DialogTitle>
          <Trans>Add server</Trans>
        </DialogTitle>
      </DialogHeader>
      <div className="flex flex-col gap-2">
        <Option
          icon={<HardDrive className="size-5" />}
          title={t`Self-hosted server`}
          body={t`With its address and the pairing code it shows on first boot.`}
          onClick={() => onStep("self")}
        />
        <Option
          icon={<Cloud className="size-5" />}
          title="Librelog Cloud"
          body={t`Sign in or create an account with your email.`}
          onClick={() => onStep("cloud")}
        />
      </div>
    </>
  );
}

function Option({
  icon,
  title,
  body,
  onClick,
}: {
  icon: React.ReactNode;
  title: string;
  body: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="border-border hover:bg-hover flex items-start gap-3 rounded-md border p-3 text-left"
    >
      <span className="text-muted-foreground mt-0.5">{icon}</span>
      <span className="flex flex-col gap-0.5">
        <span className="text-sm font-medium">{title}</span>
        <span className="text-muted-foreground text-xs">{body}</span>
      </span>
    </button>
  );
}

function useDeviceName() {
  return useQuery({
    queryKey: ["servers", "device-name"],
    queryFn: async () => (await hostname()) ?? "Librelog",
    staleTime: Infinity,
  });
}

function Label({ children }: { children: React.ReactNode }) {
  return <label className="text-xs font-medium">{children}</label>;
}

function PairStep({
  onBack,
  onPaired,
}: {
  onBack: () => void;
  onPaired: (connection: Connection) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const deviceName = useDeviceName().data ?? "";
  const probe = useMutation({
    mutationFn: async (url: string) => unwrap(await commands.probe(url)),
  });
  const pair = useMutation({
    mutationFn: async (value: { url: string; code: string; device: string }) =>
      unwrap(
        await commands.pair(
          value.url.trim(),
          value.code.trim(),
          value.device.trim() || deviceName,
          null,
        ),
      ),
    onSuccess: (connection) => {
      void queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY });
      onPaired(connection);
    },
  });
  const form = useForm({
    defaultValues: { url: "", code: "", device: "" },
    onSubmit: ({ value }) => pair.mutate(value),
  });
  const info = probe.data;

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <DialogHeader>
        <DialogTitle>
          <Trans>Connect to your server</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>Step 2 of 2</Trans>
        </DialogDescription>
      </DialogHeader>
      <form.Field name="url">
        {(field) => (
          <div className="flex flex-col gap-1.5">
            <Label>
              <Trans>Server address</Trans>
            </Label>
            <Input
              autoFocus
              placeholder="https://homelab.tail3a9.ts.net"
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                if (field.state.value.trim()) probe.mutate(field.state.value);
              }}
            />
          </div>
        )}
      </form.Field>
      <form.Field name="code">
        {(field) => (
          <div className="flex flex-col gap-1.5">
            <Label>
              <Trans>Pairing code</Trans>
            </Label>
            <Input
              className="font-mono tracking-widest uppercase"
              placeholder="K7Q-4XM"
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
            <p className="text-muted-foreground text-xs">
              <Trans>
                The first code shows in the server's log (
                <code>docker logs librelog</code>) and in pairing-code.txt in
                its data folder. A paired device makes more in Servers →
                Devices.
              </Trans>
            </p>
          </div>
        )}
      </form.Field>
      {probe.isError && (
        <p className="text-danger text-xs">{probe.error.message}</p>
      )}
      {info && (
        <div className="border-border flex items-start gap-2 rounded-md border p-3">
          <CheckCircle className="mt-0.5 size-4 shrink-0 text-emerald-600" />
          <div className="flex flex-col gap-0.5">
            <span className="text-sm font-medium">
              <Trans>
                {info.name} · librelog-server {info.version} · compatible
              </Trans>
            </span>
            <span className="text-muted-foreground text-xs">
              {info.privacy.readsPlaintextSpaces
                ? t`The server can read notes in spaces without encryption.`
                : t`The server cannot read your notes.`}{" "}
              {info.needsOwner && t`You will be this server's owner.`}
            </span>
          </div>
        </div>
      )}
      <form.Field name="device">
        {(field) => (
          <div className="flex flex-col gap-1.5">
            <Label>
              <Trans>Name of this device</Trans>
            </Label>
            <Input
              placeholder={deviceName}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          </div>
        )}
      </form.Field>
      {pair.isError && (
        <p className="text-danger text-xs">{pair.error.message}</p>
      )}
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onBack}>
          <Trans>Back</Trans>
        </Button>
        <Button type="submit" disabled={pair.isPending}>
          <Trans>Pair</Trans>
        </Button>
      </DialogFooter>
    </form>
  );
}

function CloudStep({
  onBack,
  onPaired,
}: {
  onBack: () => void;
  onPaired: (connection: Connection) => void;
}) {
  const queryClient = useQueryClient();
  const deviceName = useDeviceName().data ?? "Librelog";
  const start = useMutation({
    mutationFn: async (value: { url: string; email: string }) =>
      unwrap(
        await commands.cloudLoginStart(value.url.trim(), value.email.trim()),
      ),
  });
  const verify = useMutation({
    mutationFn: async (value: { url: string; email: string; code: string }) =>
      unwrap(
        await commands.cloudLoginVerify(
          value.url.trim(),
          value.email.trim(),
          value.code.replace(/\s/g, ""),
          deviceName,
        ),
      ),
    onSuccess: (connection) => {
      void queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY });
      onPaired(connection);
    },
  });
  const form = useForm({
    defaultValues: { url: CLOUD_URL ?? "", email: "", code: "" },
    onSubmit: ({ value }) => {
      if (start.isSuccess) verify.mutate(value);
      else start.mutate(value);
    },
  });
  const sent = start.isSuccess;
  const error = start.error ?? verify.error;

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <DialogHeader>
        <DialogTitle>
          {sent ? (
            <Trans>Check your email</Trans>
          ) : (
            <Trans>Sign in to Librelog Cloud</Trans>
          )}
        </DialogTitle>
        {sent && (
          <DialogDescription>
            <Trans>We sent a 6-digit code to {form.state.values.email}.</Trans>
          </DialogDescription>
        )}
      </DialogHeader>
      <div className={cn(["flex flex-col gap-4", sent && "hidden"])}>
        {!CLOUD_URL && (
          <form.Field name="url">
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <Label>
                  <Trans>Cloud address</Trans>
                </Label>
                <Input
                  placeholder="https://"
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                />
              </div>
            )}
          </form.Field>
        )}
        <form.Field name="email">
          {(field) => (
            <div className="flex flex-col gap-1.5">
              <Label>
                <Trans>Email</Trans>
              </Label>
              <Input
                autoFocus
                type="email"
                placeholder="you@example.com"
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </div>
          )}
        </form.Field>
        <p className="text-muted-foreground text-xs">
          <Trans>
            By continuing you accept the Terms of use and the Privacy policy.
            Your data stays in Brazil.
          </Trans>
        </p>
      </div>
      {sent && (
        <form.Field name="code">
          {(field) => (
            <Input
              autoFocus
              inputMode="numeric"
              className="text-center font-mono text-lg tracking-[0.5em]"
              placeholder="000000"
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
      )}
      {error && <p className="text-danger text-xs">{error.message}</p>}
      <DialogFooter>
        <Button
          type="button"
          variant="ghost"
          onClick={() => (sent ? start.reset() : onBack())}
        >
          <Trans>Back</Trans>
        </Button>
        <Button type="submit" disabled={start.isPending || verify.isPending}>
          {sent ? <Trans>Sign in</Trans> : <Trans>Continue with email</Trans>}
        </Button>
      </DialogFooter>
    </form>
  );
}
