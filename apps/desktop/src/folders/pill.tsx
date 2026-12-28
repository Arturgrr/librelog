import { useLingui } from "@lingui/react/macro";

import { FolderSimple, X } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useFolderSelection } from "./selection";

import { openFolder } from "~/main/nav";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { folderDisplayName } from "~/session/folders";
import { useFolderIcons } from "~/session/queries/folders";
import { TemplateIconGlyph } from "~/templates/template-icon";

export function FolderGlyph({ path }: { path: string }) {
  const icons = useFolderIcons();
  const iconOverrides = useFolderSelection((state) => state.iconOverrides);
  return (
    <TemplateIconGlyph
      icon={resolvedFolderIcon(path, icons, iconOverrides)}
      className="size-3.5 shrink-0 text-xs"
    />
  );
}

/** The folders above stay quiet and the folder stands out: `Work / ACME`. */
function FolderName({ path }: { path: string }) {
  const above = path.split("/").slice(0, -1);
  return (
    <span className="min-w-0 truncate">
      {above.length ? (
        <span className="text-faint">{above.join(" / ")} / </span>
      ) : null}
      {folderDisplayName(path)}
    </span>
  );
}

export function FolderPill({
  path,
  onOpen = openFolder,
  onRemove,
}: {
  path: string;
  onOpen?: (path: string) => void;
  onRemove?: () => void;
}) {
  const { t } = useLingui();
  return (
    <span className="bg-layer-2 text-foreground inline-flex h-6 max-w-full items-center rounded-sm text-xs">
      <button
        type="button"
        title={t`Open ${path}`}
        onClick={() => onOpen(path)}
        className={cn([
          "hover:bg-hover flex h-6 min-w-0 items-center gap-1 rounded-sm px-1.5",
          focusRingClassName,
        ])}
      >
        <FolderGlyph path={path} />
        <FolderName path={path} />
      </button>
      {onRemove ? (
        <button
          type="button"
          aria-label={t`Remove from ${path}`}
          onClick={onRemove}
          className={cn([
            "text-icon-muted hover:text-icon -ml-1 flex h-6 w-5 shrink-0 items-center justify-center rounded-sm",
            focusRingClassName,
          ])}
        >
          <X size={11} />
        </button>
      ) : null}
    </span>
  );
}

/** Folders a row belongs to, in one quiet line. */
export function FolderLine({
  folders,
  max = 2,
  className,
}: {
  folders: readonly string[];
  max?: number;
  className?: string;
}) {
  if (folders.length === 0) return null;
  return (
    <span
      title={folders.join("\n")}
      className={cn([
        "text-muted-foreground flex min-w-0 items-center gap-1.5 text-[11px] leading-4",
        className,
      ])}
    >
      <FolderSimple size={12} className="-mr-0.5 shrink-0" aria-hidden />
      {folders.slice(0, max).map((path, index) => (
        <span key={path} className="min-w-0 truncate">
          {path.split("/").join(" / ")}
          {index < Math.min(folders.length, max) - 1 ? "," : null}
        </span>
      ))}
      {folders.length > max ? (
        <span className="text-faint shrink-0">+{folders.length - max}</span>
      ) : null}
    </span>
  );
}
