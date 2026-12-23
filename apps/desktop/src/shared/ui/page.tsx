import { useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { CaretRight, type Icon, X } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { IconButton } from "./icon-button";

import { SettingsPageTitle } from "~/settings/page-title";
import { StandardContentWrapper } from "~/shared/main";

/** A screen that scrolls as a whole, with its content in one column. */
export function Page({
  children,
  wide = false,
}: {
  children: ReactNode;
  wide?: boolean;
}) {
  return (
    <StandardContentWrapper>
      <div className="@container h-full overflow-y-auto">
        <div
          className={cn([
            "mx-auto flex flex-col gap-6 px-5 pt-10 pb-10 @2xl:px-8",
            wide ? "max-w-5xl" : "max-w-3xl",
          ])}
        >
          {children}
        </div>
      </div>
    </StandardContentWrapper>
  );
}

export function PageHeader({
  title,
  mark,
  description,
  children,
}: {
  title: ReactNode;
  mark?: ReactNode;
  description?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      {mark ? (
        <span className="bg-layer-2 border-border text-icon flex size-10 shrink-0 items-center justify-center rounded-lg border-[0.5px] text-lg">
          {mark}
        </span>
      ) : null}
      <div className="min-w-32 flex-1">
        <SettingsPageTitle title={title} />
        {description ? (
          <p className="text-muted-foreground mt-0.5 text-xs">{description}</p>
        ) : null}
      </div>
      {children}
    </div>
  );
}

export function Breadcrumb({
  items,
}: {
  items: { label: string; onClick?: () => void }[];
}) {
  const { t } = useLingui();
  return (
    <nav
      aria-label={t`Path`}
      className="text-muted-foreground flex min-w-0 flex-wrap items-center gap-1 text-xs"
    >
      {items.map((item, index) => (
        <span key={index} className="flex items-center gap-1">
          {index ? (
            <CaretRight size={12} className="text-icon-faint" aria-hidden />
          ) : null}
          {item.onClick ? (
            <button
              type="button"
              onClick={item.onClick}
              className={cn(["hover:text-foreground", focusRingClassName])}
            >
              {item.label}
            </button>
          ) : (
            <span>{item.label}</span>
          )}
        </span>
      ))}
    </nav>
  );
}

export function RowCard({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn([
        "border-border divide-border-muted divide-y overflow-hidden rounded-lg border",
        className,
      ])}
    >
      {children}
    </div>
  );
}

export function RowButton({
  children,
  aside,
  onClick,
}: {
  children: ReactNode;
  aside?: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn([
        "hover:bg-hover flex w-full items-center gap-3 px-3.5 py-2.5 text-left text-sm",
        focusRingClassName,
        "focus-visible:-outline-offset-2",
      ])}
    >
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">{children}</span>
      {aside ? (
        <span className="text-muted-foreground shrink-0 text-xs">{aside}</span>
      ) : null}
    </button>
  );
}

/** A small card that leads one level down: a subfolder or a subtag. */
export function TileButton({
  icon,
  title,
  detail,
  onClick,
}: {
  icon: ReactNode;
  title: string;
  detail: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn([
        "border-border hover:bg-hover flex min-w-0 items-center gap-2.5 rounded-lg border px-3 py-2.5 text-left text-sm",
        focusRingClassName,
      ])}
    >
      <span className="text-icon-muted flex shrink-0">{icon}</span>
      <span className="min-w-0">
        <span className="block truncate font-medium">{title}</span>
        <span className="text-faint text-xs">{detail}</span>
      </span>
    </button>
  );
}

export function EmptyState({
  icon: EmptyIcon,
  title,
  description,
  children,
}: {
  icon: Icon;
  title: ReactNode;
  description?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center gap-1 px-4 py-14 text-center">
      <EmptyIcon size={22} className="text-icon-muted mb-2" aria-hidden />
      <p className="text-sm font-medium">{title}</p>
      {description ? (
        <p className="text-muted-foreground max-w-sm text-sm">{description}</p>
      ) : null}
      {children ? (
        <div className="mt-3 flex flex-wrap justify-center gap-2">
          {children}
        </div>
      ) : null}
    </div>
  );
}

export function Notice({
  icon: NoticeIcon,
  children,
  action,
  danger = false,
  onDismiss,
}: {
  icon: Icon;
  children: ReactNode;
  action?: ReactNode;
  danger?: boolean;
  onDismiss?: () => void;
}) {
  const { t } = useLingui();
  return (
    <div
      role={danger ? "alert" : "status"}
      className={cn([
        "flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border px-3.5 py-2.5 text-sm",
        danger
          ? "bg-danger-bg border-danger-border"
          : "bg-layer-2 border-border-muted",
      ])}
    >
      <NoticeIcon
        size={16}
        aria-hidden
        className={cn(["shrink-0", danger ? "text-danger" : "text-icon-muted"])}
      />
      <div className="min-w-48 flex-1">{children}</div>
      {action ? <div className="flex shrink-0 gap-1.5">{action}</div> : null}
      {onDismiss ? (
        <IconButton label={t`Dismiss`} onClick={onDismiss}>
          <X size={14} />
        </IconButton>
      ) : null}
    </div>
  );
}
