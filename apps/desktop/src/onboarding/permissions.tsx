import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";
import { useRef } from "react";

import { type PermissionStatus } from "@anlg/plugin-permissions";
import {
  AppWindow,
  ArrowRight,
  Check,
  Cursor,
  type Icon,
  Microphone,
  SpeakerHigh,
} from "@anlg/ui/components/icons";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import {
  localizeExternalMessage,
  localizeSettingsPane,
} from "~/i18n/external-messages";
import { useScreenRecordingAccess } from "~/settings/screen-recording";
import {
  closePermissionAssistant,
  usePermission,
  usePermissionGuidance,
} from "~/shared/hooks/usePermissions";

function PermissionBlock({
  enabledLabel,
  enableLabel,
  enabledBody,
  enableBody,
  Icon,
  permissionName,
  status,
  isPending,
  onAction,
  actionLabel,
  assisted = false,
  opensSettingsWhenDenied = true,
}: {
  enabledLabel: string;
  enableLabel: string;
  enabledBody: string;
  enableBody: string;
  Icon: Icon;
  permissionName: string;
  status: PermissionStatus | undefined;
  isPending: boolean;
  onAction: () => void;
  actionLabel?: string;
  assisted?: boolean;
  opensSettingsWhenDenied?: boolean;
}) {
  const { t } = useLingui();
  const isAuthorized = status === "authorized";
  const opensSettings =
    isAuthorized ||
    assisted ||
    (opensSettingsWhenDenied && status === "denied");
  const title = isAuthorized ? enabledLabel : enableLabel;
  const body = isAuthorized ? enabledBody : enableBody;

  return (
    <button
      type="button"
      onClick={onAction}
      disabled={isPending || isAuthorized}
      title={body}
      className={cn([
        "group flex w-full min-w-0 items-center gap-3 rounded-lg px-3 py-2.5 text-left transition-[background-color,scale] duration-200 ease-out",
        isAuthorized
          ? "bg-card shadow-raised"
          : "bg-primary text-primary-foreground shadow-button-contrast hover:bg-primary/90 active:scale-[0.98]",
        (isPending || isAuthorized) && "cursor-default",
        isPending && "opacity-50",
      ])}
      aria-label={
        opensSettings
          ? t`Open ${permissionName.toLowerCase()} settings`
          : (actionLabel ?? t`Enable ${permissionName.toLowerCase()}`)
      }
    >
      <div
        className={cn([
          "flex size-6 shrink-0 items-center justify-center rounded-md",
          isAuthorized
            ? "text-foreground"
            : "bg-primary-foreground/10 text-primary-foreground",
        ])}
      >
        {isAuthorized ? (
          <Check className="size-3.5" />
        ) : (
          <Icon className="size-3.5" />
        )}
      </div>
      <span
        className={cn([
          "min-w-0 flex-1 truncate text-sm font-medium",
          isAuthorized ? "text-foreground" : "text-primary-foreground",
        ])}
      >
        {title}
      </span>
      {!isAuthorized && (
        <ArrowRight
          className="text-primary-foreground/70 size-4 shrink-0 transition-transform group-hover:translate-x-0.5"
          data-testid="permission-action-arrow"
        />
      )}
    </button>
  );
}

function handleAction(
  perm: ReturnType<typeof usePermission>,
  opensSettingsWhenDenied: boolean,
  assisted = false,
) {
  // Assisted panes are granted by hand in System Settings; their request API
  // only prompts once, so every click after that would be a silent no-op.
  if (assisted || (opensSettingsWhenDenied && perm.status === "denied")) {
    perm.open();
  } else {
    perm.request();
  }
}

function ContinueWhenComplete({
  onContinue,
  hasContinuedRef,
}: {
  onContinue?: () => void;
  hasContinuedRef: { current: boolean };
}) {
  useMountEffect(() => {
    if (hasContinuedRef.current) return;
    hasContinuedRef.current = true;
    onContinue?.();
  });

  return null;
}

function PermissionsSectionContent({
  onContinue,
  accessibility,
  accessibilityGuidance,
  runtimeCapabilities = false,
}: {
  onContinue?: () => void;
  accessibility?: ReturnType<typeof usePermission>;
  accessibilityGuidance?: ReturnType<typeof usePermissionGuidance>;
  runtimeCapabilities?: boolean;
}) {
  const { t } = useLingui();
  const mic = usePermission("microphone");
  const systemAudio = usePermission("systemAudio");
  const hasContinuedRef = useRef(false);

  const isComplete =
    mic.status === "authorized" &&
    systemAudio.status === "authorized" &&
    (!accessibility || accessibility.status === "authorized");

  return (
    <div>
      {isComplete && (
        <ContinueWhenComplete
          onContinue={onContinue}
          hasContinuedRef={hasContinuedRef}
        />
      )}

      <div className="flex flex-col gap-2">
        <PermissionBlock
          enabledLabel={t`Librelog can hear your voice`}
          enableLabel={t`Help Librelog listen to you`}
          enabledBody={t`Microphone access turned on`}
          enableBody={mic.error ?? t`Use your microphone to capture your voice`}
          Icon={Microphone}
          permissionName={t`Microphone`}
          status={mic.status}
          isPending={mic.isPending}
          onAction={() => handleAction(mic, !runtimeCapabilities)}
          actionLabel={
            runtimeCapabilities && mic.status === "denied"
              ? `${t`Try again`}: ${t`Microphone`}`
              : undefined
          }
          opensSettingsWhenDenied={!runtimeCapabilities}
        />

        <PermissionBlock
          enabledLabel={t`Librelog can hear others`}
          enableLabel={t`Help Librelog listen to others`}
          enabledBody={t`System audio enabled`}
          enableBody={
            systemAudio.error ?? t`Use system audio to capture other speakers`
          }
          Icon={SpeakerHigh}
          permissionName={t`System audio`}
          status={systemAudio.status}
          isPending={systemAudio.isPending}
          onAction={() => handleAction(systemAudio, !runtimeCapabilities)}
          actionLabel={
            runtimeCapabilities && systemAudio.status === "denied"
              ? `${t`Try again`}: ${t`System audio`}`
              : undefined
          }
          opensSettingsWhenDenied={!runtimeCapabilities}
        />

        {accessibility && (
          <PermissionBlock
            enabledLabel={t`Librelog can read the meeting and type for you`}
            enableLabel={t`Help Librelog read the meeting and type for you`}
            enabledBody={t`Meeting details access turned on`}
            enableBody={
              accessibilityGuidance
                ? t`Opens System Settings and guides you to add Librelog to the ${localizeSettingsPane(accessibilityGuidance.paneTitle)} list`
                : t`Read meeting controls and visible chat`
            }
            Icon={Cursor}
            permissionName={t`Accessibility`}
            status={accessibility.status}
            isPending={accessibility.isPending}
            onAction={() =>
              handleAction(accessibility, false, Boolean(accessibilityGuidance))
            }
            assisted={Boolean(accessibilityGuidance)}
            opensSettingsWhenDenied={false}
          />
        )}
      </div>
    </div>
  );
}

function MacOSPermissionsSection({ onContinue }: { onContinue?: () => void }) {
  const accessibility = usePermission("accessibility");
  const accessibilityGuidance = usePermissionGuidance("accessibility");

  // Leaving onboarding while the assistant is up would strand its overlay on
  // top of System Settings with nothing left to dismiss it.
  useMountEffect(() => () => void closePermissionAssistant());

  return (
    <PermissionsSectionContent
      onContinue={onContinue}
      accessibility={accessibility}
      accessibilityGuidance={accessibilityGuidance}
    />
  );
}

export function PermissionsSection({
  onContinue,
}: {
  onContinue?: () => void;
}) {
  if (platform() === "macos") {
    return <MacOSPermissionsSection onContinue={onContinue} />;
  }

  return (
    <PermissionsSectionContent onContinue={onContinue} runtimeCapabilities />
  );
}

function DictationMicrophone({
  runtimeCapabilities,
}: {
  runtimeCapabilities: boolean;
}) {
  const { t } = useLingui();
  const mic = usePermission("microphone");
  return (
    <PermissionBlock
      enabledLabel={t`Librelog can hear your voice`}
      enableLabel={t`Let Librelog hear what you dictate`}
      enabledBody={t`Microphone access turned on`}
      enableBody={
        mic.error ?? t`Dictation records your voice only while you dictate`
      }
      Icon={Microphone}
      permissionName={t`Microphone`}
      status={mic.status}
      isPending={mic.isPending}
      onAction={() => handleAction(mic, !runtimeCapabilities)}
      actionLabel={
        runtimeCapabilities && mic.status === "denied"
          ? `${t`Try again`}: ${t`Microphone`}`
          : undefined
      }
      opensSettingsWhenDenied={!runtimeCapabilities}
    />
  );
}

function MacOSDictationPermissions() {
  const { t } = useLingui();
  const accessibility = usePermission("accessibility");
  const guidance = usePermissionGuidance("accessibility");

  useMountEffect(() => () => void closePermissionAssistant());

  return (
    <>
      <DictationMicrophone runtimeCapabilities={false} />
      <PermissionBlock
        enabledLabel={t`Librelog can type for you`}
        enableLabel={t`Let Librelog type into other apps`}
        enabledBody={t`Accessibility access turned on`}
        enableBody={
          guidance
            ? t`Opens System Settings and guides you to add Librelog to the ${localizeSettingsPane(guidance.paneTitle)} list`
            : t`Dictation types your words into the app you're using`
        }
        Icon={Cursor}
        permissionName={t`Accessibility`}
        status={accessibility.status}
        isPending={accessibility.isPending}
        onAction={() => handleAction(accessibility, false, Boolean(guidance))}
        assisted={Boolean(guidance)}
        opensSettingsWhenDenied={false}
      />
    </>
  );
}

/** What dictation needs: the microphone, and on macOS Accessibility to type. */
export function DictationPermissions() {
  return (
    <div className="flex flex-col gap-2">
      {platform() === "macos" ? (
        <MacOSDictationPermissions />
      ) : (
        <DictationMicrophone runtimeCapabilities />
      )}
    </div>
  );
}

/** What captures and Annotate need on macOS: to see the screen. */
export function ScreenRecordingBlock() {
  const { t } = useLingui();
  const { access, request } = useScreenRecordingAccess();
  const needsRestart = access.data === "needs_restart";
  return (
    <div className="flex flex-col gap-2">
      <PermissionBlock
        enabledLabel={t`Librelog can see your screen`}
        enableLabel={t`Let Librelog see your screen`}
        enabledBody={t`Screen Recording access turned on`}
        enableBody={t`Only while you capture, record or show something`}
        Icon={AppWindow}
        permissionName={t`Screen Recording`}
        status={
          access.data === "granted" || needsRestart ? "authorized" : "denied"
        }
        isPending={access.isPending || request.isPending}
        onAction={() => request.mutate()}
        opensSettingsWhenDenied={access.data !== "not_determined"}
      />
      {needsRestart ? (
        <p role="status" className="text-muted-foreground text-xs">
          <Trans>Allowed. Quit and reopen Librelog to use it.</Trans>
        </p>
      ) : request.isError ? (
        <p role="alert" className="text-destructive text-xs">
          {localizeExternalMessage(request.error.message)}
        </p>
      ) : null}
    </div>
  );
}
