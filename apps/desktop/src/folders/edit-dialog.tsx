import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";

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

import { setFolderDefaults, useFolderDefaults } from "./defaults";
import { useFolderSelection } from "./selection";

import { openFolder } from "~/main/nav";
import { renameNamedFolder, updateFolderIcon } from "~/session/folder-catalog";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { folderDisplayName, normalizeFolderPath } from "~/session/folders";
import { useFolderIcons } from "~/session/queries";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";
import { TagRow } from "~/tags/tag-picker";
import { useUserTemplates } from "~/templates/queries";
import { TemplateIconPicker } from "~/templates/template-icon-picker";

const NO_TEMPLATE = "none";

function folderNameOf(value: string): string | null {
  const name = normalizeFolderPath(value.trim());
  return name && !name.includes("/") ? name : null;
}

export function EditFolderDialog({
  path,
  onClose,
}: {
  path: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const icons = useFolderIcons();
  const { iconOverrides, setIconOverride, rekeyIconOverride } =
    useFolderSelection();
  const defaults = useFolderDefaults(path);
  const templates = useUserTemplates();
  const initial = {
    name: folderDisplayName(path),
    icon: resolvedFolderIcon(path, icons, iconOverrides),
    tags: defaults.tags,
    templateId: defaults.templateId,
  };
  const save = useMutation({
    mutationFn: async (value: typeof initial) => {
      const name = folderNameOf(value.name)!;
      const parent = path.slice(0, path.lastIndexOf("/") + 1);
      if (value.icon !== initial.icon) {
        await updateFolderIcon(path, value.icon);
        setIconOverride(path, value.icon);
      }
      await setFolderDefaults({
        path,
        tags: value.tags,
        templateId: value.templateId,
      });
      if (`${parent}${name}` === path) return path;
      const renamed = await renameNamedFolder(path, `${parent}${name}`);
      rekeyIconOverride(path, renamed);
      return renamed;
    },
    onSuccess: (renamed) => {
      onClose();
      if (
        renamed !== path &&
        useSidebarNotes.getState().folderFilter === path &&
        useTabs.getState().currentTab?.type === "folders"
      ) {
        openFolder(renamed);
      }
    },
  });
  const form = useForm({
    defaultValues: initial,
    onSubmit: ({ value }) => save.mutate(value),
  });

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader className="pr-6">
          <DialogTitle>
            <Trans>Edit folder</Trans>
          </DialogTitle>
          <DialogDescription>{path.split("/").join(" / ")}</DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4 text-sm"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <div className="flex flex-col gap-1.5">
            <span className="font-medium">
              <Trans>Name</Trans>
            </span>
            <div className="flex items-center gap-2">
              <form.Field name="icon">
                {(field) => (
                  <TemplateIconPicker
                    size="sm"
                    label={t`Choose folder icon`}
                    value={field.state.value}
                    onChange={field.handleChange}
                  />
                )}
              </form.Field>
              <form.Field
                name="name"
                validators={{
                  onChange: ({ value }) =>
                    folderNameOf(value)
                      ? undefined
                      : t`Enter a valid folder name.`,
                }}
              >
                {(field) => (
                  <Input
                    aria-label={t`Folder name`}
                    value={field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                  />
                )}
              </form.Field>
            </div>
          </div>
          <form.Field name="tags">
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <span className="font-medium">
                  <Trans>Folder tags</Trans>
                </span>
                <span className="text-muted-foreground text-xs">
                  <Trans>Every new note in the folder starts with them.</Trans>
                </span>
                <TagRow
                  label={t`Folder tags`}
                  tags={field.state.value}
                  onAdd={(tag) =>
                    field.handleChange([...field.state.value, tag])
                  }
                  onRemove={(tag) =>
                    field.handleChange(
                      field.state.value.filter((item) => item !== tag),
                    )
                  }
                />
              </div>
            )}
          </form.Field>
          <form.Field name="templateId">
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <span className="font-medium">
                  <Trans>Note template</Trans>
                </span>
                <span className="text-muted-foreground text-xs">
                  <Trans>The summaries of the folder's notes follow it.</Trans>
                </span>
                <Select
                  value={field.state.value || NO_TEMPLATE}
                  onValueChange={(value) =>
                    field.handleChange(value === NO_TEMPLATE ? "" : value)
                  }
                >
                  <SelectTrigger aria-label={t`Note template`}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={NO_TEMPLATE}>
                      <Trans>Your default template</Trans>
                    </SelectItem>
                    {templates.map((template) => (
                      <SelectItem key={template.id} value={template.id}>
                        {template.title || t`Untitled`}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            )}
          </form.Field>
          {save.error ? (
            <p role="alert" className="text-danger text-xs">
              {save.error.message === "folder_target_exists" ? (
                <Trans>There is already a folder with this name.</Trans>
              ) : (
                <Trans>Could not save the folder.</Trans>
              )}
            </p>
          ) : null}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={onClose}>
              <Trans>Cancel</Trans>
            </Button>
            <form.Subscribe selector={(state) => state.canSubmit}>
              {(canSubmit) => (
                <Button type="submit" disabled={!canSubmit || save.isPending}>
                  <Trans>Save</Trans>
                </Button>
              )}
            </form.Subscribe>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
