import type { I18n } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { Button } from "@anlg/ui/components/ui/button";

import {
  browseLlmEntries,
  hasActiveLlmFilters,
  type LlmEntry,
  type LlmFilters,
  type LlmProviderGroup,
  llmProviderGroup,
  NO_LLM_FILTERS,
} from "./browse";
import { LlmProviderDetail } from "./detail";
import { LlmInUseBar } from "./in-use";
import { useLlmModelLists } from "./model-lists";
import { type Provider, PROVIDERS } from "./shared";
import { useLlmProviderStatuses } from "./status";
import {
  isSubscriptionProviderId,
  type SubscriptionProviderId,
} from "./subscriptions";
import { ConnectSubscriptionDialog } from "./subscriptions/connect";
import { useLlmSelection } from "./use-selection";

import { LOCAL_CLI_PROVIDER, localCliModelLabel } from "~/ai/cli-model";
import {
  LLM_FEATURE_KEYS,
  LLM_SELECTION_KEYS,
  type LlmFeature,
  llmSelection,
} from "~/ai/llm-features";
import { screenHistoryAvailable } from "~/screen-history/system";
import {
  FilterBar,
  FilterChip,
  FilterDivider,
  FilterGroup,
} from "~/settings/ai/shared/filter-chips";
import { ModelFunctionCards } from "~/settings/ai/shared/function-cards";
import { useBuiltinProviderListed } from "~/settings/ai/shared/list-builtin";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import { providerDisplayName } from "~/settings/ai/shared/provider-labels";
import {
  ProviderList,
  type ProviderListItem,
} from "~/settings/ai/shared/provider-list";
import type { ProviderSetup } from "~/settings/ai/shared/provider-setup";
import { MissingSetupLabel } from "~/settings/ai/shared/provider-setup-label";
import {
  type ModelPickerVariant,
  ModelSettingsShell,
} from "~/settings/ai/shared/settings-shell";
import { SummaryFallbackSetting } from "~/settings/model-select";
import { useSetSettingValues } from "~/settings/queries";
import { useConfigValues } from "~/shared/config";

export function LlmModelPicker({ variant }: { variant: ModelPickerVariant }) {
  const { t, i18n } = useLingui();
  const statuses = useLlmProviderStatuses();
  const lists = useLlmModelLists(statuses.providers);
  const [feature, setFeature] = useState<LlmFeature>("notes");
  const selection = useLlmSelection(statuses, feature);
  const [search, setSearch] = useState("");
  const [filters, setFilters] = useState<LlmFilters>(NO_LLM_FILTERS);
  const [focusedId, setFocusedId] = useState<string | null>(null);
  const [connectingId, setConnectingId] =
    useState<SubscriptionProviderId | null>(null);

  const builtinListed = useBuiltinProviderListed();
  const visibleEntries = browseLlmEntries(
    builtinListed ? PROVIDERS : PROVIDERS.filter(({ id }) => id !== "builtin"),
    lists,
    search,
    filters,
  );
  const current = selection.current;
  const focused =
    visibleEntries.find(({ provider }) => provider.id === focusedId) ??
    visibleEntries.find(({ provider }) => provider.id === current?.provider) ??
    visibleEntries[0];
  const filtering = hasActiveLlmFilters(search, filters);
  const visibleModelCount = visibleEntries.reduce(
    (count, entry) => count + entry.models.length,
    0,
  );

  const toListItem = (entry: LlmEntry): ProviderListItem => ({
    id: entry.provider.id,
    name: providerDisplayName(entry.provider, i18n),
    icon: entry.provider.icon,
    ...describeLlmProvider(
      entry,
      statuses.providers[entry.provider.id]!.setup,
      entry.provider.id === current?.provider,
      i18n,
    ),
  });
  const groups = (
    [
      ["local", t`On this computer`],
      ["subscription", t`Subscriptions`],
      ["api", t`API key`],
      ["custom", t`Custom`],
    ] as const satisfies ReadonlyArray<readonly [LlmProviderGroup, string]>
  ).flatMap(([group, label]) => {
    const items = visibleEntries
      .filter(({ provider }) => llmProviderGroup(provider) === group)
      .map(toListItem);
    return items.length > 0
      ? [{ id: group, label, items, collapsible: group === "api" }]
      : [];
  });

  const focusProvider = (providerId: string) => {
    if (!visibleEntries.some(({ provider }) => provider.id === providerId)) {
      setSearch("");
      setFilters(NO_LLM_FILTERS);
    }
    setFocusedId(providerId);
  };

  return (
    <>
      {selection.persistDefault}
      <ModelSettingsShell
        variant={variant}
        title={<Trans>Intelligence</Trans>}
        subtitle={
          <Trans>
            The models that write summaries, answer in chat and clean up
            dictation.
          </Trans>
        }
        search={search}
        onSearchChange={setSearch}
        inUse={
          <div className="flex flex-col gap-2">
            {variant === "page" ? (
              <LlmFunctions
                active={feature}
                onChoose={(next) => {
                  setFeature(next);
                  setFocusedId(null);
                  setFilters({
                    ...NO_LLM_FILTERS,
                    readsImages: next === "screens",
                  });
                }}
              />
            ) : null}
            <LlmInUseBar
              main={feature === "notes"}
              compact={variant === "page"}
              current={current}
              isPending={selection.isPending}
              metadata={
                current
                  ? lists[current.provider]?.result?.metadata[current.model]
                  : undefined
              }
              showMissingModelWarning={selection.showMissingModelWarning}
            />
            {variant === "page" && feature === "notes" ? (
              <SummaryFallbackSetting />
            ) : null}
          </div>
        }
        filters={
          <FilterBar
            label={t`Filter providers and models`}
            summary={
              visibleModelCount > 0 ? (
                <Plural
                  value={visibleModelCount}
                  one="# model"
                  other="# models"
                />
              ) : undefined
            }
          >
            <FilterGroup label={t`Where it runs`}>
              {(
                [
                  ["all", t`All`],
                  ["local", t`On this computer`],
                  ["subscription", t`Subscription`],
                  ["api", t`API key`],
                ] as const
              ).map(([where, label]) => (
                <FilterChip
                  key={where}
                  pressed={filters.where === where}
                  onClick={() => setFilters((value) => ({ ...value, where }))}
                >
                  {label}
                </FilterChip>
              ))}
            </FilterGroup>
            <FilterDivider />
            <FilterChip
              pressed={filters.readsImages}
              onClick={() =>
                setFilters((value) => ({
                  ...value,
                  readsImages: !value.readsImages,
                }))
              }
            >
              <Trans>Reads images</Trans>
            </FilterChip>
          </FilterBar>
        }
        isEmpty={visibleEntries.length === 0}
        onClearFilters={() => {
          setSearch("");
          setFilters(NO_LLM_FILTERS);
        }}
        list={
          <ProviderList
            label={t`Language model providers`}
            groups={groups}
            focusedId={focused?.provider.id}
            onFocus={setFocusedId}
            expandAll={filtering}
          />
        }
        detail={
          focused ? (
            <LlmProviderDetail
              key={focused.provider.id}
              entry={focused}
              setup={statuses.providers[focused.provider.id]!.setup}
              current={current}
              main={feature === "notes"}
              filtering={filtering}
              promptToSelect={variant === "page"}
              onSelect={selection.select}
              onConnect={(providerId) => {
                if (isSubscriptionProviderId(providerId)) {
                  setConnectingId(providerId);
                }
              }}
              onFocusProvider={focusProvider}
            />
          ) : null
        }
      />
      <ConnectSubscriptionDialog
        promptToSelect={variant === "page"}
        provider={
          connectingId
            ? PROVIDERS.find((provider) => provider.id === connectingId)
            : undefined
        }
        onOpenChange={(open) => {
          if (!open) {
            setConnectingId(null);
          }
        }}
      />
    </>
  );
}

function LlmFunctions({
  active,
  onChoose,
}: {
  active: LlmFeature;
  onChoose: (feature: LlmFeature) => void;
}) {
  const { t, i18n } = useLingui();
  const values = useConfigValues(LLM_SELECTION_KEYS);
  const setValues = useSetSettingValues();
  const card = (id: LlmFeature, label: string) => {
    const { provider, model, own } = llmSelection(id, values);
    const entry = PROVIDERS.find((candidate) => candidate.id === provider);
    return {
      id,
      label,
      icon: entry?.icon,
      model: !model
        ? undefined
        : provider === LOCAL_CLI_PROVIDER
          ? localCliModelLabel(model)
          : displayLlmModelId(model),
      provider: entry
        ? providerDisplayName(entry, i18n)
        : provider === LOCAL_CLI_PROVIDER
          ? t`Command-line tool`
          : undefined,
      follows: own ? undefined : t`same as summaries`,
    };
  };
  const chosen = llmSelection(active, values);
  const follow = LLM_FEATURE_KEYS[active];
  return (
    <div className="flex flex-col gap-2">
      <ModelFunctionCards
        functions={[
          card("notes", t`Summaries and titles`),
          card("assistant", t`Assistant`),
          card("cleanup", t`Dictation cleanup`),
          card("screens", t`Shared screens`),
          ...(screenHistoryAvailable() ? [card("recap", t`Day recap`)] : []),
        ]}
        active={active}
        onChoose={onChoose}
      />
      {(active === "assistant" || active === "cleanup") && chosen.own ? (
        <Button
          size="sm"
          variant="ghost"
          className="self-start"
          onClick={() =>
            setValues({ [follow.provider]: "", [follow.model]: "" })
          }
        >
          <Trans>Use the same model as summaries</Trans>
        </Button>
      ) : null}
    </div>
  );
}

function describeLlmProvider(
  { provider, list }: LlmEntry,
  setup: ProviderSetup,
  inUse: boolean,
  i18n: I18n,
): Pick<ProviderListItem, "subtitle" | "status" | "statusLabel"> {
  const subtitle = describeLlmSubtitle(provider, setup, list);

  if (inUse && setup.kind === "ready") {
    return { subtitle, status: "in_use" };
  }

  switch (setup.kind) {
    case "ready":
      return {
        subtitle,
        status: "connected",
        statusLabel:
          llmProviderGroup(provider) === "local"
            ? i18n._(msg`Available`)
            : i18n._(msg`Connected`),
      };
    case "checking":
      return { subtitle, status: "checking" };
    case "rejected":
      return { subtitle, status: "error" };
    default:
      return { subtitle, status: "inactive" };
  }
}

function describeLlmSubtitle(
  provider: Provider,
  setup: ProviderSetup,
  list: LlmEntry["list"],
) {
  switch (setup.kind) {
    case "checking":
      return <Trans>Checking…</Trans>;
    case "rejected":
      return <Trans>Key rejected</Trans>;
    case "stopped":
      return provider.id === "apple_foundation" ? (
        <Trans>Not available on this Mac</Trans>
      ) : provider.id === "antigravity" ? (
        <Trans>Not signed in</Trans>
      ) : provider.id === "builtin" ? (
        <Trans>Not available in this version</Trans>
      ) : (
        <Trans>Server stopped</Trans>
      );
    case "unavailable":
      return <Trans>Not available on this Mac</Trans>;
    case "missing":
      return (
        <MissingSetupLabel
          fields={setup.fields}
          subscription={provider.authKind === "subscription"}
        />
      );
    case "ready":
      if (list?.error) {
        return <Trans>Couldn’t load models</Trans>;
      }
      if (provider.id === "builtin" && list?.result?.models.length === 0) {
        return <Trans>Download a model to start</Trans>;
      }
      if (list?.result) {
        return (
          <Plural
            value={list.result.models.length}
            one="# model"
            other="# models"
          />
        );
      }
      return provider.id === "apple_foundation" ? (
        <Trans>Built into macOS</Trans>
      ) : (
        <Trans>Loading models…</Trans>
      );
  }
}
