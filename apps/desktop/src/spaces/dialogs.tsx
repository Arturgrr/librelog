import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";

import type { Member } from "@anlg/plugin-server";
import {
  FileText,
  ListChecks,
  Paperclip,
  UsersThree,
  Waveform,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  copyToPersonal,
  loadNoteContents,
  moveToTeam,
  useSpaceDialog,
} from "./moving";
import type { Team } from "./queries";

import { useServerGet } from "~/settings/servers/api";
import { useTabs } from "~/store/zustand/tabs";

/** The questions asked before a note changes hands, for the open note. */
export function SpaceDialogs({ sessionId }: { sessionId: string }) {
  const { dialog, close } = useSpaceDialog();
  const shown = dialog?.sessionId === sessionId ? dialog : null;
  return (
    <Dialog open={shown !== null} onOpenChange={(open) => !open && close()}>
      {shown?.kind === "move" ? (
        <MoveToTeam
          sessionId={sessionId}
          team={shown.team}
          folder={shown.folder}
          onClose={close}
        />
      ) : shown ? (
        <CopyToPersonal
          sessionId={sessionId}
          team={shown.team}
          onClose={close}
        />
      ) : null}
    </Dialog>
  );
}

function MoveToTeam({
  sessionId,
  team,
  folder,
  onClose,
}: {
  sessionId: string;
  team: Team;
  folder: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const { data: contents } = useQuery({
    queryKey: ["spaces", "contents", sessionId],
    queryFn: () => loadNoteContents(sessionId),
    staleTime: 0,
  });
  const members = useServerGet<Member[]>(
    team.connectionId,
    `/v1/spaces/${team.spaceId}/members`,
  );
  const move = useMutation({
    mutationFn: () => moveToTeam(sessionId, team, folder),
    onSuccess: () => {
      onClose();
      toast.success(t`Waiting to be sent to ${team.name}`, {
        description: t`It goes a few minutes after your last change. Until then you can take it back.`,
      });
    },
    onError: (error) => toast.error(error.message),
  });
  const title = contents?.title.trim() || t`Untitled`;
  const count = (value: number | undefined) =>
    value === undefined ? "" : value === 0 ? t`None` : String(value);

  return (
    <DialogContent className="max-w-md">
      <DialogHeader>
        <DialogTitle>
          <Trans>Move to {team.name}?</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>
            “{title}” becomes the company's. Once sent, it does not go back to
            your personal notes.
          </Trans>
        </DialogDescription>
      </DialogHeader>
      <section className="flex flex-col gap-2 text-sm">
        <h3 className="font-medium">
          <Trans>What goes along</Trans>
        </h3>
        <ul className="border-border divide-border divide-y rounded-md border">
          <Item
            icon={<Waveform />}
            label={t`Recording and transcript`}
            detail={contents && !contents.hasAudio ? t`No recording` : ""}
          />
          <Item icon={<FileText />} label={t`Summary and notes`} />
          <Item
            icon={<ListChecks />}
            label={t`Tasks`}
            detail={count(contents?.tasks)}
          />
          <Item
            icon={<Paperclip />}
            label={t`Attachments`}
            detail={count(contents?.attachments)}
          />
          <Item
            icon={<UsersThree />}
            label={t`Participants`}
            detail={t`Only names and email addresses`}
          />
        </ul>
      </section>
      <section className="flex flex-col gap-2 text-sm">
        <h3 className="font-medium">
          <Trans>Who will see it</Trans>
        </h3>
        <p className="text-muted-foreground max-h-24 overflow-y-auto text-xs">
          {members.data
            ? members.data.map((member) => member.name).join(", ")
            : t`Everyone in ${team.name}`}
        </p>
      </section>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          <Trans>Cancel</Trans>
        </Button>
        <Button disabled={move.isPending} onClick={() => move.mutate()}>
          <Trans>Move to {team.name}</Trans>
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}

function Item({
  icon,
  label,
  detail,
}: {
  icon: ReactNode;
  label: string;
  detail?: string;
}) {
  return (
    <li className="flex items-center gap-2.5 px-3 py-2">
      <span className="text-muted-foreground [&_svg]:size-4">{icon}</span>
      <span className="flex-1">{label}</span>
      <span className="text-muted-foreground text-xs">{detail}</span>
    </li>
  );
}

function CopyToPersonal({
  sessionId,
  team,
  onClose,
}: {
  sessionId: string;
  team: Team | null;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const copy = useMutation({
    mutationFn: () => copyToPersonal(sessionId),
    onSuccess: ({ id, filesFailed }) => {
      onClose();
      useTabs.getState().openNew({ type: "sessions", id });
      if (filesFailed)
        toast.warning(t`Copied, but not all of the note's files came along.`);
      else toast.success(t`Copied to your personal notes`);
    },
    onError: (error) => toast.error(error.message),
  });
  return (
    <DialogContent className="max-w-sm">
      <DialogHeader>
        <DialogTitle>
          <Trans>Copy to Personal?</Trans>
        </DialogTitle>
        <DialogDescription>
          {team ? (
            <Trans>
              The original note stays in {team.name}. Only you have the copy,
              and changes to one do not reach the other.
            </Trans>
          ) : (
            <Trans>
              The original note stays the company's. Only you have the copy, and
              changes to one do not reach the other.
            </Trans>
          )}
        </DialogDescription>
      </DialogHeader>
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          <Trans>Cancel</Trans>
        </Button>
        <Button disabled={copy.isPending} onClick={() => copy.mutate()}>
          <Trans>Copy to Personal</Trans>
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
