import { t } from "@lingui/core/macro";

/**
 * What an agent did, in the app's language. The MCP servers write it in
 * English; a line they add later shows as they wrote it.
 */
export function describeActivity(summary: string): string {
  switch (summary) {
    case "Read a transcript page":
      return t`Read a transcript page`;
    case "Exported a meeting":
      return t`Exported a meeting`;
    case "Marked a next step done":
      return t`Marked a next step done`;
    case "Opened a next step again":
      return t`Opened a next step again`;
    case "Added to a note":
      return t`Added to a note`;
    case "Added a live note":
      return t`Added a live note`;
    case "Proposed an item in a live meeting":
      return t`Proposed an item in a live meeting`;
    case "Moved a note out of its folder":
      return t`Moved a note out of its folder`;
    case "Started recording":
      return t`Started recording`;
    case "Paused the recording":
      return t`Paused the recording`;
    case "Resumed the recording":
      return t`Resumed the recording`;
    case "Stopped the recording":
      return t`Stopped the recording`;
    case "Read an annotation":
      return t`Read an annotation`;
    case "Replied to an annotation":
      return t`Replied to an annotation`;
    case "Resolved an annotation":
      return t`Resolved an annotation`;
    case "Opened an annotation again":
      return t`Opened an annotation again`;
    case "Listed jobs":
      return t`Listed transcriptions`;
  }
  const count = /^(Listed|Searched)\D* (\d+)(?: (.+))?$/.exec(summary);
  if (count) {
    const found = Number(count[2]);
    switch (count[3]) {
      case "meetings":
        return t`Listed meetings: ${found}`;
      case "folders":
        return t`Listed folders: ${found}`;
      case "next steps":
        return t`Listed next steps: ${found}`;
      case "annotations":
        return t`Listed annotations: ${found}`;
      case "found":
        return t`Searched meetings: ${found} found`;
    }
  }
  const named =
    /^(Created the note|Renamed a note to|Moved a note to|Read the context of|Read) (.+)$/s.exec(
      summary,
    );
  if (named) {
    const name = named[2]!;
    switch (named[1]) {
      case "Created the note":
        return t`Created the note ${name}`;
      case "Renamed a note to":
        return t`Renamed a note to ${name}`;
      case "Moved a note to":
        return t`Moved a note to ${name}`;
      case "Read the context of":
        return t`Read the context of ${name}`;
      case "Read":
        return t`Read ${name}`;
    }
  }
  if (summary.startsWith("Caught up since")) return t`Asked what is new`;
  return summary;
}
