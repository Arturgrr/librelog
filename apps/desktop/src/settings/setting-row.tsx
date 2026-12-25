import { Trans } from "@lingui/react/macro";
import { type ReactNode, useId } from "react";

import { Buildings } from "@anlg/ui/components/icons";
import { Switch } from "@anlg/ui/components/ui/switch";
import { cn } from "@anlg/utils";

import type { SettingId } from "./search-index";

import { isManagedRow } from "~/shared/managed-policy";

export const SETTING_CONTROL_CLASS = "h-7 w-full";

export function SettingRow({
  id,
  title,
  description,
  controlWidth = "fixed",
  managed: managedRow,
  children,
}: {
  /** The row's name in settings search and `librelog://settings/<page>#<id>` links. */
  id?: SettingId;
  title: ReactNode;
  description?: ReactNode;
  controlWidth?: "fixed" | "content";
  /** Locked by the organization; by default, what the policy says of `id`. */
  managed?: boolean;
  children: (labelProps: {
    "aria-labelledby": string;
    "aria-describedby": string | undefined;
  }) => ReactNode;
}) {
  const titleId = useId();
  const descriptionId = useId();
  const managed = managedRow ?? isManagedRow(id);

  return (
    <div
      data-setting-id={id}
      className={cn([
        "flex w-full min-w-0 items-center justify-between gap-4 rounded-sm",
        "transition-[outline-color] duration-500",
        "data-[setting-highlighted]:outline-ring data-[setting-highlighted]:outline-2 data-[setting-highlighted]:outline-offset-4",
      ])}
    >
      <div className="min-w-0 flex-1">
        <h3 id={titleId} className="mb-1 text-sm font-medium">
          {title}
        </h3>
        {description && (
          <p id={descriptionId} className="text-muted-foreground text-xs">
            {description}
          </p>
        )}
      </div>
      <div
        className={cn([
          "flex justify-end",
          controlWidth === "fixed" && "w-48 max-w-full min-w-0",
          controlWidth !== "fixed" && "shrink-0",
        ])}
      >
        {managed ? (
          <ManagedNote />
        ) : (
          children({
            "aria-labelledby": titleId,
            "aria-describedby": description ? descriptionId : undefined,
          })
        )}
      </div>
    </div>
  );
}

/** Takes the place of a control the organization locked. */
export function ManagedNote() {
  return (
    <span className="text-muted-foreground inline-flex items-center gap-1.5 text-xs">
      <Buildings className="size-3.5 shrink-0" aria-hidden />
      <Trans>Managed by your organization</Trans>
    </span>
  );
}

export function SettingSwitchRow({
  id,
  title,
  description,
  checked,
  onChange,
  disabled = false,
  managed,
}: {
  id?: SettingId;
  title: ReactNode;
  description?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  managed?: boolean;
}) {
  return (
    <SettingRow
      id={id}
      title={title}
      description={description}
      controlWidth="content"
      managed={managed}
    >
      {(labelProps) => (
        <Switch
          {...labelProps}
          checked={checked}
          onCheckedChange={onChange}
          disabled={disabled}
        />
      )}
    </SettingRow>
  );
}
