import { Trans, useLingui } from "@lingui/react/macro";

import { House, UsersThree } from "@anlg/ui/components/icons";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { canWrite } from "./moving";
import type { Team } from "./queries";

const PERSONAL = "personal";

/** Whose a new note is, asked before it exists. */
export function SpaceDestination({
  teams,
  value,
  recording,
  onChange,
}: {
  teams: Team[];
  value: Team | null;
  recording: boolean;
  onChange: (spaceId: string | null) => void;
}) {
  const { t } = useLingui();
  return (
    <div className="flex flex-col gap-1 pb-1">
      <div className="flex min-w-0 items-center gap-2">
        <span className="text-muted-foreground w-16 shrink-0 text-xs">
          <Trans>Space</Trans>
        </span>
        <Select
          value={value?.spaceId ?? PERSONAL}
          onValueChange={(next) => onChange(next === PERSONAL ? null : next)}
        >
          <SelectTrigger
            className="h-7 min-w-0 flex-1"
            aria-label={t`Space of the note`}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={PERSONAL}>
              <span className="flex items-center gap-1.5">
                <House className="size-3.5" />
                <Trans>Personal</Trans>
              </span>
            </SelectItem>
            {teams.map((team) => (
              <SelectItem
                key={team.spaceId}
                value={team.spaceId}
                disabled={!canWrite(team)}
              >
                <span className="flex items-center gap-1.5">
                  <UsersThree className="size-3.5" />
                  {team.name}
                </span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <p className="text-muted-foreground pl-[4.5rem] text-xs">
        {!value ? (
          <Trans>Only you see it.</Trans>
        ) : recording ? (
          <Trans>
            Everyone in {value.name} ({value.memberCount}) can see it after the
            meeting. Nothing is sent while recording.
          </Trans>
        ) : (
          <Trans>
            Everyone in {value.name} ({value.memberCount}) can see it a few
            minutes after your last change.
          </Trans>
        )}
      </p>
    </div>
  );
}
