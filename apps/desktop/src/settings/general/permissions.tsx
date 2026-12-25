import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import type { PermissionStatus } from "@anlg/plugin-permissions";
import { ArrowRight, Check, WarningCircle } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { localizeSettingsPane } from "~/i18n/external-messages";
import { useScreenRecordingAccess } from "~/settings/screen-recording";
import {
  closePermissionAssistant,
  usePermission,
  usePermissionGuidance,
} from "~/shared/hooks/usePermissions";

function PermissionRow({
  title,
  description,
  status,
  isPending,
  error,
  onRequest,
  onOpen,
  assisted = false,
  runtimeCapability = false,
}: {
  title: string;
  description: string;
  status: PermissionStatus | undefined;
  isPending: boolean;
  error?: string | null;
  onRequest: () => void;
  onOpen: () => void;
  assisted?: boolean;
  runtimeCapability?: boolean;
}) {
  const { t } = useLingui();
  const isAuthorized = status === "authorized";
  const isDenied = status === "denied";

  const handleButtonClick = () => {
    if (runtimeCapability) {
      if (!isAuthorized) {
        onRequest();
      }
      return;
    }

    if (assisted || isAuthorized || isDenied) {
      onOpen();
    } else {
      onRequest();
    }
  };

  return (
    <div className="flex items-center justify-between gap-4">
      <div className="flex-1">
        <div
          className={cn([
            "mb-1 flex items-center gap-2",
            !isAuthorized && "text-foreground",
          ])}
        >
          {!isAuthorized && <WarningCircle className="size-4" />}
          <h3 className="text-sm font-medium">{title}</h3>
        </div>
        <p className="text-muted-foreground text-xs">{description}</p>
        {error && (
          <p role="alert" className="text-danger mt-1 text-xs">
            {error}
          </p>
        )}
      </div>
      <Button
        variant={isAuthorized ? "ghost" : "default"}
        size="icon"
        onClick={handleButtonClick}
        disabled={isPending || (runtimeCapability && isAuthorized)}
        className={cn([
          "size-8",
          isAuthorized &&
            "text-foreground hover:text-foreground hover:bg-transparent",
        ])}
        aria-label={
          runtimeCapability
            ? isDenied
              ? t`Try again: ${title}`
              : title
            : assisted || isAuthorized || isDenied
              ? t`Open ${title.toLowerCase()} settings`
              : t`Request ${title.toLowerCase()} permission`
        }
      >
        {isAuthorized ? (
          <Check className="size-4" />
        ) : (
          <ArrowRight className="size-5" />
        )}
      </Button>
    </div>
  );
}

function PermissionGroup({
  title,
  children,
}: {
  title: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <div>
      <h3 className="text-muted-foreground mb-3 text-xs font-semibold tracking-wide uppercase">
        {title}
      </h3>
      <div className="flex flex-col gap-4">{children}</div>
    </div>
  );
}

export function Permissions() {
  if (platform() === "macos") {
    return <MacOSPermissions />;
  }

  return (
    <div className="flex flex-col gap-8">
      <AudioPermissions runtimeCapabilities />
    </div>
  );
}

function AudioPermissions({
  runtimeCapabilities = false,
}: {
  runtimeCapabilities?: boolean;
}) {
  const { t } = useLingui();
  const mic = usePermission("microphone");
  const systemAudio = usePermission("systemAudio");

  return (
    <PermissionGroup title={<Trans>Audio</Trans>}>
      <PermissionRow
        title={t`Microphone`}
        description={t`Record your voice in meetings and calls.`}
        status={mic.status}
        isPending={mic.isPending}
        error={mic.error}
        onRequest={mic.request}
        onOpen={mic.open}
        runtimeCapability={runtimeCapabilities}
      />
      <PermissionRow
        title={t`System audio`}
        description={t`Record other participants in meetings.`}
        status={systemAudio.status}
        isPending={systemAudio.isPending}
        error={systemAudio.error}
        onRequest={systemAudio.request}
        onOpen={systemAudio.open}
        runtimeCapability={runtimeCapabilities}
      />
    </PermissionGroup>
  );
}

function MacOSPermissions() {
  const { t } = useLingui();
  const accessibility = usePermission("accessibility");
  const accessibilityGuidance = usePermissionGuidance("accessibility");
  const screen = useScreenRecordingAccess();

  // Leaving settings while the assistant is up would strand its overlay on top
  // of System Settings with nothing left to dismiss it.
  useMountEffect(() => () => void closePermissionAssistant());

  return (
    <div className="flex flex-col gap-8">
      <AudioPermissions />

      <PermissionRow
        title={t`Accessibility`}
        description={
          accessibilityGuidance
            ? t`Opens System Settings and guides you to add Librelog to the ${localizeSettingsPane(accessibilityGuidance.paneTitle)} list.`
            : t`Read meeting controls and visible chat.`
        }
        status={accessibility.status}
        isPending={accessibility.isPending}
        onRequest={accessibility.request}
        onOpen={accessibility.open}
        assisted={Boolean(accessibilityGuidance)}
      />

      <PermissionRow
        title={t`Screen Recording`}
        description={
          screen.access.data === "needs_restart"
            ? t`Allowed. Quit and reopen Librelog to use it.`
            : t`Capture your screen, draw on it and keep screen memory.`
        }
        status={
          screen.access.data === "granted"
            ? "authorized"
            : screen.access.data === "not_determined"
              ? "neverRequested"
              : "denied"
        }
        isPending={screen.access.isPending || screen.request.isPending}
        onRequest={() => screen.request.mutate()}
        onOpen={() => screen.open.mutate()}
      />
    </div>
  );
}
