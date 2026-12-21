import { Plural, useLingui } from "@lingui/react/macro";

import { Link } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";

import { useBacklinks } from "~/session/backlinks";
import { useTabs } from "~/store/zustand/tabs";

/**
 * The notes that link to this one with `@` or `[[`, listed from the header
 * so a note shows where it is referenced; hidden while nothing links here.
 */
export function Backlinks({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const backlinks = useBacklinks(sessionId);
  const openCurrent = useTabs((state) => state.openCurrent);

  if (backlinks.length === 0) return null;
  const count = backlinks.length;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          className="text-muted-foreground h-6 shrink-0 gap-1 px-1.5 text-xs"
          aria-label={t`Notes that link here`}
        >
          <Link className="size-3.5" aria-hidden="true" />
          <Plural value={count} one="# link" other="# links" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="max-w-72">
        {backlinks.map((backlink) => (
          <DropdownMenuItem
            key={backlink.id}
            onSelect={() => openCurrent({ type: "sessions", id: backlink.id })}
          >
            <span className="truncate">{backlink.title || t`Untitled`}</span>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
