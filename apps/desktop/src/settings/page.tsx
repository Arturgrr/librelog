import { useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { SettingsPageTitle } from "~/settings/page-title";
import { useTabs } from "~/store/zustand/tabs";

export type SettingsPageSection = {
  id: string;
  label: string;
  content: ReactNode;
};

/** A settings page; `sections` splits a long one into parts shown one at a time. */
export function SettingsPage({
  title,
  lead,
  wide = false,
  sections,
  children,
}: {
  title: ReactNode;
  lead?: ReactNode;
  wide?: boolean;
  sections?: SettingsPageSection[];
  children?: ReactNode;
}) {
  const { t } = useLingui();
  const currentTab = useTabs((state) => state.currentTab);
  const updateState = useTabs((state) => state.updateSettingsTabState);
  const requested =
    currentTab?.type === "settings" ? currentTab.state.section : null;
  const active =
    sections?.find((section) => section.id === requested) ?? sections?.[0];

  return (
    <div
      className={cn([
        "mx-auto flex w-full flex-col gap-6",
        wide ? "max-w-5xl" : "max-w-3xl",
      ])}
    >
      <div>
        <SettingsPageTitle title={title} />
        {lead ? (
          <p className="text-muted-foreground mt-1 text-sm">{lead}</p>
        ) : null}
      </div>
      {sections && active ? (
        <div
          role="tablist"
          aria-label={t`Parts of this page`}
          className="border-border-muted scrollbar-hide -mt-3 flex shrink-0 gap-4 overflow-x-auto border-b"
        >
          {sections.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={id === active.id}
              onClick={() => {
                if (currentTab?.type === "settings")
                  updateState(currentTab, { ...currentTab.state, section: id });
              }}
              className={cn([
                "text-ui -mb-px shrink-0 rounded-t-sm border-b-2 pt-1 pb-2 whitespace-nowrap",
                focusRingClassName,
                "focus-visible:-outline-offset-2",
                id === active.id
                  ? "border-foreground font-ui-medium text-foreground"
                  : "text-muted-foreground hover:text-foreground border-transparent",
              ])}
            >
              {label}
            </button>
          ))}
        </div>
      ) : null}
      <div
        key={active?.id}
        role={active ? "tabpanel" : undefined}
        aria-label={active?.label}
        className="flex flex-col gap-10"
      >
        {active ? active.content : children}
      </div>
    </div>
  );
}

export function SettingsSection({
  title,
  description,
  action,
  children,
}: {
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section>
      <div className="mb-4 flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1">
          <h2 className="font-sans text-lg font-semibold">{title}</h2>
          {description ? (
            <p className="text-muted-foreground mt-0.5 text-xs">
              {description}
            </p>
          ) : null}
        </div>
        {action}
      </div>
      <div className="flex flex-col gap-6">{children}</div>
    </section>
  );
}
