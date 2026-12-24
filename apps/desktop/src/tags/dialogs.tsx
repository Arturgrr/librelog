import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { create } from "zustand";

import { PencilSimple, Sparkle, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import {
  findSimilarTags,
  isUnderTag,
  moveTagName,
  normalizeTagName,
  splitTagName,
  type TagNode,
} from "./names";
import { openTag } from "./open";
import { deleteTag, moveTag, useTagTree } from "./queries";

import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { IconButton } from "~/shared/ui/icon-button";
import { Notice, RowCard } from "~/shared/ui/page";
import { SearchBox } from "~/shared/ui/search-box";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";

type TagDialogState =
  | { kind: "edit" | "merge" | "delete"; tag: string }
  | { kind: "organize" };

export const useTagDialog = create<{
  dialog: TagDialogState | null;
  show: (dialog: TagDialogState | null) => void;
}>((set) => ({ dialog: null, show: (dialog) => set({ dialog }) }));

const TOP = "/";
const DRAG_TYPE = "application/x-librelog-tag";

/** The open tag and the notes' filter follow a tag that changed its name. */
function followTag(from: string, to: string | null) {
  const { tagFilter, setTagFilter } = useSidebarNotes.getState();
  if (tagFilter && isUnderTag(tagFilter, from)) {
    setTagFilter(to && moveTagName(tagFilter, from, to));
  }
  const { currentTab, openNew } = useTabs.getState();
  if (currentTab?.type === "tag" && isUnderTag(currentTab.id, from)) {
    if (to) openTag(moveTagName(currentTab.id, from, to));
    else openNew({ type: "notes" });
  }
}

function useMoveTag(onDone?: () => void) {
  const { t } = useLingui();
  return useMutation({
    mutationFn: ({ from, to }: { from: string; to: string }) =>
      moveTag(from, to),
    onSuccess: (_, { from, to }) => {
      followTag(from, to);
      toast.success(t`#${from} is now #${to}`);
      onDone?.();
    },
    onError: () => toast.error(t`Could not change the tag.`),
  });
}

export function TagDialogs() {
  const dialog = useTagDialog((state) => state.dialog);
  const show = useTagDialog((state) => state.show);
  const close = () => show(null);
  switch (dialog?.kind) {
    case "edit":
      return (
        <EditTagDialog key={dialog.tag} tag={dialog.tag} onClose={close} />
      );
    case "merge":
      return (
        <MergeTagDialog key={dialog.tag} tag={dialog.tag} onClose={close} />
      );
    case "delete":
      return <DeleteTagDialog tag={dialog.tag} onClose={close} />;
    case "organize":
      return <OrganizeTagsDialog onClose={close} />;
    default:
      return null;
  }
}

function TagModal({
  title,
  description,
  className,
  children,
  onClose,
}: {
  title: string;
  description: string;
  className?: string;
  children: ReactNode;
  onClose: () => void;
}) {
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={cn(["sm:max-w-lg", className])}>
        <DialogHeader className="pr-6">
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        {children}
      </DialogContent>
    </Dialog>
  );
}

function Preview({ label, tag }: { label: ReactNode; tag: string }) {
  return (
    <div className="bg-layer-2 flex flex-col gap-1 rounded-lg px-3.5 py-3 text-xs">
      <p className="text-muted-foreground">{label}</p>
      <p className="break-all">#{tag}</p>
    </div>
  );
}

function EditTagDialog({ tag, onClose }: { tag: string; onClose: () => void }) {
  const { t } = useLingui();
  const tree = useTagTree();
  const move = useMoveTag(onClose);
  const { path, name } = splitTagName(tag);
  const target = (value: { name: string; parent: string }) =>
    normalizeTagName(
      value.parent === TOP ? value.name : `${value.parent}/${value.name}`,
    );
  const form = useForm({
    defaultValues: { name, parent: path ? path.slice(0, -1) : TOP },
    onSubmit: ({ value }) => {
      const to = target(value);
      if (!to || to === tag) return onClose();
      move.mutate({ from: tag, to });
    },
  });
  const parents = tree.filter((node) => !isUnderTag(node.path, tag));

  return (
    <TagModal
      title={t`Rename or move the tag`}
      description={t`The change reaches every note, task, capture and dictation with the tag.`}
      onClose={onClose}
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          void form.handleSubmit();
        }}
      >
        <form.Field name="name">
          {(field) => (
            <label className="flex flex-col gap-1.5 text-sm">
              <span className="font-medium">
                <Trans>Name</Trans>
              </span>
              <Input
                autoFocus
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="parent">
          {(field) => (
            <div className="flex flex-col gap-1.5 text-sm">
              <span className="font-medium">
                <Trans>Inside</Trans>
              </span>
              <Select
                value={field.state.value}
                onValueChange={field.handleChange}
              >
                <SelectTrigger aria-label={t`Inside`}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={TOP}>
                    <Trans>None, it stays at the top</Trans>
                  </SelectItem>
                  {parents.map((node) => (
                    <SelectItem key={node.path} value={node.path}>
                      {node.path}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        </form.Field>
        <form.Subscribe selector={(state) => state.values}>
          {(values) => {
            const to = target(values);
            const joins =
              to !== null &&
              to !== tag &&
              tree.some((node) => node.path === to);
            return (
              <>
                {to ? (
                  <Preview
                    label={
                      joins ? (
                        <Trans>This tag exists, so the two become one</Trans>
                      ) : (
                        <Trans>It becomes</Trans>
                      )
                    }
                    tag={to}
                  />
                ) : (
                  <p className="text-danger text-xs">
                    <Trans>
                      Use letters, numbers, - or _, starting with a letter.
                    </Trans>
                  </p>
                )}
                <DialogFooter>
                  <Button type="button" variant="outline" onClick={onClose}>
                    <Trans>Cancel</Trans>
                  </Button>
                  <Button type="submit" disabled={!to || move.isPending}>
                    <Trans>Save</Trans>
                  </Button>
                </DialogFooter>
              </>
            );
          }}
        </form.Subscribe>
      </form>
    </TagModal>
  );
}

function MergeTagDialog({
  tag,
  onClose,
}: {
  tag: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const tree = useTagTree();
  const move = useMoveTag(onClose);
  const [to, setTo] = useState("");
  const targets = tree.filter((node) => !isUnderTag(node.path, tag));

  return (
    <TagModal
      title={t`Join #${tag} with another tag`}
      description={t`The two become one. The subtags go along.`}
      onClose={onClose}
    >
      <div className="flex flex-col gap-1.5 text-sm">
        <span className="font-medium">
          <Trans>It becomes</Trans>
        </span>
        <Select value={to} onValueChange={setTo}>
          <SelectTrigger aria-label={t`It becomes`}>
            <SelectValue placeholder={t`Choose a tag`} />
          </SelectTrigger>
          <SelectContent>
            {targets.map((node) => (
              <SelectItem key={node.path} value={node.path}>
                {node.path}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {to ? (
        <Preview
          label={
            <Plural
              value={tree.find((node) => node.path === tag)?.count ?? 0}
              one="# note changes to"
              other="# notes change to"
            />
          }
          tag={to}
        />
      ) : null}
      <DialogFooter>
        <Button variant="outline" onClick={onClose}>
          <Trans>Cancel</Trans>
        </Button>
        <Button
          disabled={!to || move.isPending}
          onClick={() => move.mutate({ from: tag, to })}
        >
          <Trans context="tags">Join</Trans>
        </Button>
      </DialogFooter>
    </TagModal>
  );
}

function DeleteTagDialog({
  tag,
  onClose,
}: {
  tag: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const hasSubtags = useTagTree().some((node) =>
    node.path.startsWith(`${tag}/`),
  );
  const remove = useMutation({
    mutationFn: () => deleteTag(tag),
    onSuccess: () => {
      followTag(tag, null);
      toast.success(t`Tag deleted`);
      onClose();
    },
    onError: () => toast.error(t`Could not change the tag.`),
  });
  return (
    <DestructiveConfirmationDialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={t`Delete the tag #${tag}?`}
      description={
        hasSubtags
          ? t`The notes stay where they are and only lose the tag. Its subtags go too.`
          : t`The notes stay where they are and only lose the tag.`
      }
      confirmLabel={t`Delete tag`}
      isPending={remove.isPending}
      onConfirm={() => remove.mutate()}
    />
  );
}

function OrganizeTagsDialog({ onClose }: { onClose: () => void }) {
  const { t } = useLingui();
  const tree = useTagTree();
  const move = useMoveTag();
  const [query, setQuery] = useState("");
  const [dismissed, setDismissed] = useState<string[]>([]);
  const similar = findSimilarTags(
    tree.filter((node) => !dismissed.includes(node.path)),
  );
  const wanted = query.trim().toLowerCase().replace(/^#/, "");
  const visible = tree.filter(({ path }) => path.includes(wanted));

  return (
    <TagModal
      title={t`Organize tags`}
      description={t`Drag a tag onto another to make it a subtag.`}
      className="sm:max-w-2xl"
      onClose={onClose}
    >
      {similar ? (
        <Notice
          icon={Sparkle}
          action={
            <>
              <Button
                size="sm"
                disabled={move.isPending}
                onClick={() => move.mutate(similar)}
              >
                <Trans context="tags">Join</Trans>
              </Button>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => setDismissed([...dismissed, similar.from])}
              >
                <Trans>Dismiss</Trans>
              </Button>
            </>
          }
        >
          <span className="block font-medium">
            <Trans>
              #{similar.from} and #{similar.to} look like the same tag
            </Trans>
          </span>
          <span className="text-muted-foreground text-xs">
            <Trans>
              What has #{similar.from} would get #{similar.to}.
            </Trans>
          </span>
        </Notice>
      ) : null}
      <SearchBox
        value={query}
        onChange={setQuery}
        placeholder={t`Search tags...`}
      />
      {visible.length ? (
        <RowCard className="max-h-80 overflow-y-auto">
          {visible.map((node) => (
            <OrganizeRow
              key={node.path}
              node={node}
              flat={Boolean(wanted)}
              onDropTag={(from) => {
                const to = `${node.path}/${splitTagName(from).name}`;
                if (to !== from && !isUnderTag(node.path, from)) {
                  move.mutate({ from, to });
                }
              }}
            />
          ))}
        </RowCard>
      ) : (
        <p className="text-muted-foreground py-6 text-center text-sm">
          {wanted
            ? t`No tag with this name.`
            : t`Write # in a note to make the first tag.`}
        </p>
      )}
    </TagModal>
  );
}

function OrganizeRow({
  node: { path, count },
  flat,
  onDropTag,
}: {
  node: TagNode;
  flat: boolean;
  onDropTag: (from: string) => void;
}) {
  const { t } = useLingui();
  const show = useTagDialog((state) => state.show);
  const [over, setOver] = useState(false);
  const depth = flat ? 0 : path.split("/").length - 1;
  return (
    <div
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData(DRAG_TYPE, path);
        event.dataTransfer.effectAllowed = "move";
      }}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes(DRAG_TYPE)) return;
        event.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(event) => {
        event.preventDefault();
        setOver(false);
        const from = event.dataTransfer.getData(DRAG_TYPE);
        if (from && from !== path) onDropTag(from);
      }}
      style={{ paddingLeft: 14 + depth * 18 }}
      className={cn([
        "flex h-9 items-center gap-2 pr-1.5 text-sm",
        over && "bg-hover",
      ])}
    >
      <span className="text-faint">#</span>
      <span className="min-w-0 flex-1 truncate">
        {flat ? path : splitTagName(path).name}
      </span>
      <span className="text-muted-foreground pr-1 text-xs">
        <Plural value={count} one="# note" other="# notes" />
      </span>
      <IconButton
        label={t`Rename ${path}`}
        onClick={() => show({ kind: "edit", tag: path })}
      >
        <PencilSimple size={14} />
      </IconButton>
      <IconButton
        label={t`Delete ${path}`}
        onClick={() => show({ kind: "delete", tag: path })}
      >
        <Trash size={14} />
      </IconButton>
    </div>
  );
}
