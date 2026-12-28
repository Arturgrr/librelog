import { Trans, useLingui } from "@lingui/react/macro";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useState } from "react";

import type { CaptureEntry } from "@anlg/plugin-capture";
import {
  Camera,
  Gear,
  Highlighter,
  VideoCamera,
} from "@anlg/ui/components/icons";

import { useLibrarySelection } from "./library-selection";
import { ListHeader } from "./list-header";

import { type CaptureLibraryItem, useCaptureLibrary } from "~/capture/library";
import { useItemFolders } from "~/folders/membership";
import { FolderLine } from "~/folders/pill";
import { openSettingsPage } from "~/settings/links";
import { useConfigValue } from "~/shared/config";
import { useTimeText } from "~/shared/hooks/useDateTimeText";
import { useDayGroups } from "~/shared/hooks/useDayGroups";
import { IconButton } from "~/shared/ui/icon-button";
import { ListEmpty, ListRow } from "~/shared/ui/list-row";
import { NavLabel } from "~/shared/ui/nav-row";
import { SearchBox } from "~/shared/ui/search-box";

const KIND_ICONS = {
  annotation: Highlighter,
  screenshot: Camera,
  video: VideoCamera,
  gif: VideoCamera,
};

export function useCaptureText() {
  const { t } = useLingui();
  return (item: CaptureLibraryItem) => {
    if (item.kind === "annotation") {
      return {
        icon: KIND_ICONS.annotation,
        title: item.annotation.narration || t`Annotation`,
        type: t`Annotation`,
      };
    }
    const types: Record<CaptureEntry["kind"], string> = {
      screenshot: t`Picture`,
      video: t`Video`,
      gif: t`GIF`,
    };
    return {
      icon: KIND_ICONS[item.capture.kind],
      title:
        item.capture.path
          .split(/[\\/]/)
          .pop()
          ?.replace(/\.[^.]+$/, "") ?? item.id,
      type: types[item.capture.kind],
    };
  };
}

export function CapturesNav() {
  const { t } = useLingui();
  const timeText = useTimeText();
  const [query, setQuery] = useState("");
  const { items, version, isLoading } = useCaptureLibrary();
  const describe = useCaptureText();
  const showFolders = useConfigValue("tag_captures_and_dictations");
  const folders = useItemFolders("capture");
  const openedId = useLibrarySelection((state) => state.captureId);
  const wanted = query.trim().toLocaleLowerCase();
  const visible = items.filter((item) => {
    const { title, type } = describe(item);
    return [title, type, ...(folders.get(item.id) ?? [])].some((text) =>
      text.toLocaleLowerCase().includes(wanted),
    );
  });
  const groups = useDayGroups(visible, (item) => item.time);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <ListHeader title={t`Captures`}>
        <IconButton
          label={t`Capture settings`}
          onClick={() => openSettingsPage("capture")}
        >
          <Gear size={15} />
        </IconButton>
      </ListHeader>
      <div className="px-px pb-2">
        <SearchBox
          value={query}
          onChange={setQuery}
          placeholder={t`Search captures...`}
        />
      </div>
      <div className="scrollbar-hide flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto pb-4">
        {groups.map((group) => (
          <section key={group.label} className="flex flex-col gap-0.5">
            <NavLabel>{group.label}</NavLabel>
            {group.items.map((item) => {
              const { icon, title, type } = describe(item);
              const thumbnail =
                item.kind === "capture" ? item.capture.thumbnailPath : "";
              return (
                <ListRow
                  key={`${item.kind}:${item.id}`}
                  title={title}
                  icon={icon}
                  media={
                    thumbnail ? (
                      <img
                        src={`${convertFileSrc(thumbnail)}?v=${version}`}
                        alt=""
                        loading="lazy"
                        className="bg-layer-2 h-7 w-10 shrink-0 rounded-sm object-cover"
                      />
                    ) : undefined
                  }
                  detail={
                    <>
                      <span className="shrink-0">{type}</span>
                      <span className="shrink-0 font-mono">
                        {timeText(item.time)}
                      </span>
                      {showFolders ? (
                        <FolderLine
                          folders={folders.get(item.id) ?? []}
                          max={1}
                          className="leading-[inherit]"
                        />
                      ) : null}
                    </>
                  }
                  selected={item.id === openedId}
                  onClick={() =>
                    useLibrarySelection.setState({ captureId: item.id })
                  }
                />
              );
            })}
          </section>
        ))}
        {visible.length === 0 && !isLoading ? (
          <ListEmpty>
            {wanted ? (
              <Trans>No captures match your search.</Trans>
            ) : (
              <Trans>
                Nothing captured yet. Your screenshots, recordings and
                annotations appear here.
              </Trans>
            )}
          </ListEmpty>
        ) : null}
      </div>
    </div>
  );
}
