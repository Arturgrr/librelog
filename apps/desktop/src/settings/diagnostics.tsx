import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import type { ReactNode } from "react";

import {
  commands as localSttCommands,
  type SttDevice,
} from "@anlg/plugin-local-stt";
import {
  commands as permissionsCommands,
  type Permission,
} from "@anlg/plugin-permissions";
import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import {
  CheckCircle,
  CircleNotch,
  Info,
  WarningCircle,
  XCircle,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { cn } from "@anlg/utils";

import { useConnectionHealth } from "~/settings/ai/stt/health";
import { RollBackSetting } from "~/settings/general/roll-back";
import { formatSize } from "~/settings/general/storage/disk-usage";
import { openSettingsPage, revealSetting } from "~/settings/links";
import { SettingsPage, SettingsSection } from "~/settings/page";
import { RecoveryList, useRecoveryItems } from "~/settings/recovery";
import { type SettingsTab } from "~/store/zustand/tabs";
import { useMicrophoneDevice } from "~/stt/microphone-priority";

type Level = "ok" | "warning" | "error" | "pending" | "info";

const GB = 1024 ** 3;

/** How worrying `free` bytes on the disk that holds Librelog's data are. */
export function diskSpaceLevel(free: number | null): Level {
  if (free === null) return "info";
  if (free < 2 * GB) return "error";
  if (free < 10 * GB) return "warning";
  return "ok";
}

/**
 * The GPU local transcription can use: one that hasn't failed, else one
 * that failed (Auto skips it until the failures are forgotten), else none.
 */
export function pickGpu(devices: SttDevice[]) {
  const gpus = devices.filter((device) => device.kind === "gpu");
  const working = gpus.find((device) => !device.failed);
  if (working) return { gpu: working, failed: false };
  if (gpus[0]) return { gpu: gpus[0], failed: true };
  return null;
}

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

function openSettings(tab: SettingsTab, section?: string, id?: string) {
  openSettingsPage(tab, section);
  if (id) revealSetting(id);
}

function StatusIcon({ level }: { level: Level }) {
  const className = "size-4 shrink-0";
  switch (level) {
    case "ok":
      return <CheckCircle className={cn([className, "text-green-600"])} />;
    case "warning":
      return <WarningCircle className={cn([className, "text-amber-600"])} />;
    case "error":
      return <XCircle className={cn([className, "text-danger"])} />;
    case "pending":
      return (
        <CircleNotch
          className={cn([className, "text-muted-foreground animate-spin"])}
        />
      );
    case "info":
      return <Info className={cn([className, "text-muted-foreground"])} />;
  }
}

function Check({
  title,
  level,
  detail,
  children,
}: {
  title: ReactNode;
  level: Level;
  detail: ReactNode;
  children?: ReactNode;
}) {
  return (
    <li className="flex flex-col gap-2 py-3">
      <div className="flex items-start gap-2">
        <span className="mt-0.5">
          <StatusIcon level={level} />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <p className="text-sm font-medium">{title}</p>
          <div className="text-muted-foreground text-sm">{detail}</div>
        </div>
      </div>
      {children ? (
        <div className="flex flex-wrap gap-2 pl-6">{children}</div>
      ) : null}
    </li>
  );
}

function TranscriptionModelCheck() {
  const health = useConnectionHealth();
  const level: Level =
    health.status === "success"
      ? "ok"
      : health.status === "error"
        ? "error"
        : health.status === "pending"
          ? "pending"
          : "info";
  return (
    <Check
      title={<Trans>Transcription model</Trans>}
      level={level}
      detail={
        health.message ??
        (level === "ok" ? <Trans>The model is ready.</Trans> : null)
      }
    >
      {level === "ok" ? null : (
        <Button
          size="sm"
          variant="outline"
          onClick={() => openSettings("transcription")}
        >
          <Trans>Open transcription settings</Trans>
        </Button>
      )}
    </Check>
  );
}

function MicrophoneCheck() {
  const device = useMicrophoneDevice();
  const permission = useQuery({
    queryKey: ["diagnostics", "permission", "microphone"],
    queryFn: async () =>
      unwrap(await permissionsCommands.checkPermission("microphone")),
  });
  const devices = useQuery({
    queryKey: ["diagnostics", "microphones"],
    queryFn: async () =>
      unwrap(await transcriptionCommands.listMicrophoneDevices()),
  });
  const level = useMutation({
    mutationFn: async () =>
      unwrap(await transcriptionCommands.checkMicrophone(device || null)),
  });

  const denied =
    permission.data !== undefined && permission.data !== "authorized";
  const none = devices.data !== undefined && devices.data.length === 0;
  const status: Level =
    permission.isPending || devices.isPending
      ? "pending"
      : denied || none || permission.isError || devices.isError
        ? "error"
        : level.data && !level.data.heard
          ? "warning"
          : "ok";

  let detail: ReactNode;
  if (status === "pending") detail = <Trans>Checking…</Trans>;
  else if (denied)
    detail = <Trans>Librelog isn't allowed to use the microphone.</Trans>;
  else if (none) detail = <Trans>No microphone is connected.</Trans>;
  else if (permission.isError || devices.isError)
    detail = <Trans>Librelog couldn't open the microphone.</Trans>;
  else if (level.isError) detail = level.error.message;
  else if (level.data?.heard)
    detail = (
      <Trans>
        The microphone hears you (loudest {Math.round(level.data.loudestDbfs)}{" "}
        dBFS).
      </Trans>
    );
  else if (level.data)
    detail = (
      <Trans>
        The microphone heard almost nothing. Check that it isn't muted and that
        the right one is chosen.
      </Trans>
    );
  else
    detail = (
      <Trans>
        Access is allowed and {devices.data?.length ?? 0} microphones are
        connected. Test the level to check that it hears you.
      </Trans>
    );

  return (
    <Check title={<Trans>Microphone</Trans>} level={status} detail={detail}>
      {denied ? (
        <Button
          size="sm"
          variant="outline"
          onClick={() =>
            void permissionsCommands
              .openPermission("microphone")
              .then(() => permission.refetch())
          }
        >
          <Trans>Allow microphone access</Trans>
        </Button>
      ) : null}
      {!denied && !none ? (
        <Button
          size="sm"
          variant="outline"
          disabled={level.isPending}
          onClick={() => level.mutate()}
        >
          {level.isPending ? (
            <Trans>Speak now…</Trans>
          ) : (
            <Trans>Test the level</Trans>
          )}
        </Button>
      ) : null}
      <Button
        size="sm"
        variant="ghost"
        onClick={() =>
          openSettings("notes", "recording", "microphone-priority")
        }
      >
        <Trans>Choose a microphone</Trans>
      </Button>
    </Check>
  );
}

function MacPermissionCheck({
  permission,
  title,
  missing,
}: {
  permission: Permission;
  title: ReactNode;
  missing: ReactNode;
}) {
  const status = useQuery({
    queryKey: ["diagnostics", "permission", permission],
    queryFn: async () =>
      unwrap(await permissionsCommands.checkPermission(permission)),
  });
  const level: Level = status.isPending
    ? "pending"
    : status.data === "authorized"
      ? "ok"
      : "error";
  return (
    <Check
      title={title}
      level={level}
      detail={
        level === "ok" ? (
          <Trans>Allowed.</Trans>
        ) : level === "pending" ? (
          <Trans>Checking…</Trans>
        ) : (
          missing
        )
      }
    >
      {level === "error" ? (
        <Button
          size="sm"
          variant="outline"
          onClick={() => openSettings("privacy", "permissions")}
        >
          <Trans>Open permissions</Trans>
        </Button>
      ) : null}
    </Check>
  );
}

function LinuxPortalCheck() {
  const portal = useQuery({
    queryKey: ["diagnostics", "desktop-shortcuts"],
    queryFn: () => shortcutCommands.desktopShortcuts(),
  });
  const askAgain = useMutation({
    mutationFn: () => shortcutCommands.askDesktopAgain(),
    onSettled: () => void portal.refetch(),
  });
  const state = portal.data?.state;
  const level: Level = !state
    ? "pending"
    : state.type === "bound" || state.type === "unused"
      ? "ok"
      : state.type === "waiting"
        ? "pending"
        : "error";

  let detail: ReactNode;
  if (!state) detail = <Trans>Checking…</Trans>;
  else if (state.type === "bound")
    detail = <Trans>Your desktop runs Librelog's shortcuts.</Trans>;
  else if (state.type === "unused")
    detail = (
      <Trans>
        Shortcuts don't need the desktop's permission here, or none is set.
      </Trans>
    );
  else if (state.type === "waiting")
    detail = <Trans>Your desktop is asking whether to allow them.</Trans>;
  else if (state.type === "dismissed")
    detail = (
      <Trans>
        The desktop's shortcut dialog was dismissed, so shortcuts don't work
        outside Librelog.
      </Trans>
    );
  else detail = state.message;

  return (
    <>
      <Check
        title={<Trans>Desktop shortcuts</Trans>}
        level={level}
        detail={detail}
      >
        {state?.type === "dismissed" || state?.type === "failed" ? (
          <Button
            size="sm"
            variant="outline"
            disabled={askAgain.isPending}
            onClick={() => askAgain.mutate()}
          >
            <Trans>Ask the desktop again</Trans>
          </Button>
        ) : null}
      </Check>
      <Check
        title={<Trans>Screen and computer audio</Trans>}
        level="info"
        detail={
          <Trans>
            Your desktop asks each time Librelog records the screen or captures
            it. If nothing appears, check that xdg-desktop-portal and your
            desktop's portal backend are installed and running.
          </Trans>
        }
      />
    </>
  );
}

function CapturePermissionChecks() {
  const os = platform();
  if (os === "macos") {
    return (
      <>
        <MacPermissionCheck
          permission="systemAudio"
          title={<Trans>Computer audio</Trans>}
          missing={
            <Trans>
              Librelog can't record other people in calls until you allow
              computer audio.
            </Trans>
          }
        />
        <MacPermissionCheck
          permission="screenRecording"
          title={<Trans>Screen recording</Trans>}
          missing={
            <Trans>
              Screenshots, screen recordings and Annotate need screen recording
              access.
            </Trans>
          }
        />
      </>
    );
  }
  if (os === "linux") return <LinuxPortalCheck />;
  return (
    <Check
      title={<Trans>Screen and computer audio</Trans>}
      level="ok"
      detail={<Trans>Windows doesn't ask for a permission for these.</Trans>}
    />
  );
}

function AccelerationCheck() {
  const devices = useQuery({
    queryKey: ["diagnostics", "stt-devices"],
    queryFn: async () => unwrap(await localSttCommands.listSttDevices()),
  });
  const forget = useMutation({
    mutationFn: async () =>
      unwrap(await localSttCommands.forgetSttGpuFailures()),
    onSettled: () => void devices.refetch(),
  });
  const pick = devices.data ? pickGpu(devices.data) : undefined;
  const level: Level = devices.isPending
    ? "pending"
    : devices.isError
      ? "warning"
      : !pick
        ? "info"
        : pick.failed
          ? "warning"
          : "ok";
  const name = pick ? `${pick.gpu.name} (${pick.gpu.backend})` : "";

  let detail: ReactNode;
  if (devices.isPending) detail = <Trans>Checking…</Trans>;
  else if (devices.isError)
    detail = <Trans>Librelog couldn't list the graphics hardware.</Trans>;
  else if (!pick)
    detail = (
      <Trans>
        No usable GPU was found, so local transcription runs on the processor.
        It works, but slower.
      </Trans>
    );
  else if (pick.failed)
    detail = (
      <Trans>
        {name} failed before, so local transcription uses the processor instead.
        Try it again after updating its driver.
      </Trans>
    );
  else detail = <Trans>Local transcription can use {name}.</Trans>;

  return (
    <Check
      title={<Trans>Graphics acceleration</Trans>}
      level={level}
      detail={detail}
    >
      {pick?.failed ? (
        <Button
          size="sm"
          variant="outline"
          disabled={forget.isPending}
          onClick={() => forget.mutate()}
        >
          <Trans>Try the GPU again</Trans>
        </Button>
      ) : null}
    </Check>
  );
}

function DiskSpaceCheck() {
  const { i18n } = useLingui();
  const usage = useQuery({
    queryKey: ["diagnostics", "disk"],
    queryFn: async () => unwrap(await transcriptionCommands.storageUsage([])),
  });
  const free = usage.data?.free_bytes ?? null;
  const level: Level = usage.isPending ? "pending" : diskSpaceLevel(free);
  const size = free === null ? "" : formatSize(free, i18n.locale);

  let detail: ReactNode;
  if (usage.isPending) detail = <Trans>Checking…</Trans>;
  else if (free === null)
    detail = <Trans>Librelog couldn't read the free space.</Trans>;
  else if (level === "ok") detail = <Trans>{size} free.</Trans>;
  else
    detail = (
      <Trans>
        Only {size} free. Recordings and models need room; delete old audio or
        unused models.
      </Trans>
    );

  return (
    <Check title={<Trans>Disk space</Trans>} level={level} detail={detail}>
      {level === "warning" || level === "error" ? (
        <Button
          size="sm"
          variant="outline"
          onClick={() => openSettings("app", undefined, "disk-usage")}
        >
          <Trans>Open storage</Trans>
        </Button>
      ) : null}
    </Check>
  );
}

function RecoveryCheck() {
  const { data: items, isPending } = useRecoveryItems();
  const count = items?.length ?? 0;
  return (
    <Check
      title={<Trans>Unfinished work</Trans>}
      level={isPending ? "pending" : count > 0 ? "warning" : "ok"}
      detail={
        isPending ? (
          <Trans>Checking…</Trans>
        ) : count > 0 ? (
          <Trans>
            {count} transcriptions or summaries failed or stopped making
            progress.
          </Trans>
        ) : (
          <Trans>Nothing needs your attention.</Trans>
        )
      }
    >
      {count > 0 ? (
        <Button
          size="sm"
          variant="outline"
          onClick={() => openSettings("diagnostics", "recovery")}
        >
          <Trans>Open recovery</Trans>
        </Button>
      ) : null}
    </Check>
  );
}

/**
 * One page that checks what recording, transcription and capture depend
 * on, each check pointing at the setting that fixes it.
 */
export function SettingsDiagnostics() {
  const { t } = useLingui();
  return (
    <SettingsPage
      title={<Trans>Diagnostics and recovery</Trans>}
      sections={[
        {
          id: "checks",
          label: t`Checks`,
          content: (
            <SettingsSection
              title={<Trans>Diagnostics</Trans>}
              description={
                <Trans>
                  Checks what recording and transcription need. Each problem
                  links to the setting that fixes it.
                </Trans>
              }
            >
              <ul className="flex flex-col divide-y">
                <TranscriptionModelCheck />
                <MicrophoneCheck />
                <CapturePermissionChecks />
                <AccelerationCheck />
                <DiskSpaceCheck />
                <RecoveryCheck />
              </ul>
            </SettingsSection>
          ),
        },
        {
          id: "recovery",
          label: t`Recovery`,
          content: (
            <>
              <RecoveryList />
              <RollBackSetting />
            </>
          ),
        },
      ]}
    />
  );
}
