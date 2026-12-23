import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { MagnifyingGlass } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { ListHeader } from "./list-header";
import { useSettingsNavGroups } from "./settings-nav-groups";

import { openSettingsPage, revealSetting } from "~/settings/links";
import { searchSettings } from "~/settings/search-index";
import { NavLabel, NavRow } from "~/shared/ui/nav-row";
import { SearchBox } from "~/shared/ui/search-box";
import { settingsPlace, useTabs } from "~/store/zustand/tabs";

export function SettingsNav() {
  const { i18n, t } = useLingui();
  const groups = useSettingsNavGroups();
  const [search, setSearch] = useState("");
  const currentTab = useTabs((state) => state.currentTab);
  const activeTab =
    currentTab?.type === "settings"
      ? settingsPlace(currentTab.state).tab
      : null;

  const query = search.trim().toLowerCase();
  const visibleGroups = query
    ? groups
        .map((group) =>
          group.label.toLowerCase().includes(query)
            ? group
            : {
                ...group,
                items: group.items.filter((item) =>
                  item.label.toLowerCase().includes(query),
                ),
              },
        )
        .filter((group) => group.items.length > 0)
    : groups;
  const pageLabels = new Map(
    groups.flatMap((group) =>
      group.items.map((item) => [item.id, item.label] as const),
    ),
  );
  const settingResults = searchSettings(
    search,
    (message) => i18n._(message),
    (tab) => pageLabels.get(tab),
  );

  return (
    <div className="flex h-full w-full flex-col overflow-hidden">
      <ListHeader title={t`Settings`} />
      <div className="px-2 pb-2">
        <SearchBox
          value={search}
          placeholder={t`Search settings...`}
          onChange={setSearch}
        />
      </div>
      <div className="scrollbar-hide flex-1 overflow-y-auto px-2">
        <div className="flex flex-col gap-4 pb-6">
          {visibleGroups.length === 0 && settingResults.length === 0 ? (
            <div className="text-muted-foreground px-3 py-8 text-center">
              <MagnifyingGlass
                size={32}
                className="text-muted-foreground/70 mx-auto mb-2"
              />
              <p className="text-sm">
                <Trans>No results found.</Trans>
              </p>
            </div>
          ) : null}
          {settingResults.length > 0 ? (
            <div className="flex flex-col gap-0.5">
              <NavLabel>
                <Trans>Settings</Trans>
              </NavLabel>
              {settingResults.map((result) => (
                <button
                  key={result.id}
                  type="button"
                  onClick={() => {
                    openSettingsPage(result.tab, result.section);
                    revealSetting(result.id);
                  }}
                  className={cn([
                    "text-ui flex w-full flex-col rounded-sm px-1.5 py-1 text-left",
                    "text-muted-foreground hover:bg-hover active:bg-pressed hover:text-foreground",
                    focusRingClassName,
                  ])}
                >
                  <span className="text-foreground truncate">
                    {result.title}
                  </span>
                  <span className="text-faint text-small truncate">
                    {result.page}
                  </span>
                </button>
              ))}
            </div>
          ) : null}
          {visibleGroups.map((group) => (
            <div key={group.label} className="flex flex-col gap-0.5">
              <NavLabel>{group.label}</NavLabel>
              {group.items.map((item) => (
                <NavRow
                  key={item.id}
                  icon={item.icon}
                  label={item.label}
                  active={activeTab === item.id}
                  onClick={() => openSettingsPage(item.id)}
                />
              ))}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
