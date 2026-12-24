import { Trans } from "@lingui/react/macro";

import { ArrowsInSimple, ArrowsOutSimple } from "@anlg/ui/components/icons";
import { DropdownMenuItem } from "@anlg/ui/components/ui/dropdown-menu";

import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

/** Switches every note between a centered column and the window's full width. */
export function FullWidth() {
  const fullWidth = useConfigValue("note_full_width");
  const setFullWidth = useSetSettingValue("note_full_width");

  return (
    <DropdownMenuItem
      onClick={(event) => {
        event.preventDefault();
        setFullWidth(!fullWidth);
      }}
      className="cursor-pointer"
    >
      {fullWidth ? <ArrowsInSimple /> : <ArrowsOutSimple />}
      <span>
        {fullWidth ? (
          <Trans>Center note text</Trans>
        ) : (
          <Trans>Use full width</Trans>
        )}
      </span>
    </DropdownMenuItem>
  );
}
