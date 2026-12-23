import type { Publication } from "@anlg/plugin-server";
import { Camera, Image, Play, SpeakerHigh } from "@anlg/ui/components/icons";

export function KindIcon({ kind }: { kind: Publication["kind"] }) {
  const Icon =
    kind === "video"
      ? Play
      : kind === "audio"
        ? SpeakerHigh
        : kind === "gif"
          ? Image
          : Camera;
  return (
    <span className="bg-layer-2 flex size-8 shrink-0 items-center justify-center rounded">
      <Icon className="size-4" />
    </span>
  );
}
