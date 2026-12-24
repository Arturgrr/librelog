import { Trans } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { Button } from "@anlg/ui/components/ui/button";

import {
  availableShortcuts,
  type ShortcutGroupId,
  type ShortcutKey,
} from "./registry";
import { ShortcutRow } from "./row";

import { openSettingsPage } from "~/settings/links";
import { SettingsSection } from "~/settings/page";
import { RowCard } from "~/shared/ui/page";

/** A feature's shortcuts on its own page, the same rows as on Shortcuts. */
export function ShortcutGroup({
  group,
  keys,
  title,
}: {
  group: ShortcutGroupId;
  keys?: readonly ShortcutKey[];
  title?: ReactNode;
}) {
  const shown = availableShortcuts().filter((definition) =>
    keys ? keys.includes(definition.key) : definition.group === group,
  );
  if (shown.length === 0) return null;
  return (
    <SettingsSection
      title={title ?? <Trans>Shortcuts</Trans>}
      action={
        <Button
          variant="ghost"
          size="sm"
          onClick={() => openSettingsPage("shortcuts")}
        >
          <Trans>See all shortcuts</Trans>
        </Button>
      }
    >
      <RowCard>
        {shown.map(({ key }) => (
          <ShortcutRow key={key} shortcut={key} />
        ))}
      </RowCard>
    </SettingsSection>
  );
}
