import { useLingui } from "@lingui/react/macro";

import type { Counts, LeftOut } from "@anlg/plugin-library";

/** What a backup holds, or what restoring it adds. */
export function BackupCounts({ counts }: { counts: Counts }) {
  const { t, i18n } = useLingui();
  const rows: [string, number][] = [
    [t`Notes`, counts.notes],
    [t`Transcripts`, counts.transcripts],
    [t`Recordings`, counts.recordings],
    [t`Attachments`, counts.attachments],
    [t`Folders`, counts.folders],
    [t`Contacts`, counts.contacts],
    [t`Tags`, counts.tags],
    [t`Tasks`, counts.tasks],
    [t`Templates`, counts.templates],
    [t`Note types`, counts.noteTypes],
    [t`Chats`, counts.chats],
    [t`Daily notes`, counts.dailyNotes],
    [t`Dictations`, counts.dictations],
    [t`Screen captures`, counts.captures],
    [t`Annotations`, counts.annotations],
    [t`Settings`, counts.settings],
  ];

  return (
    <dl className="grid grid-cols-2 gap-x-6 gap-y-1 text-xs">
      {rows
        .filter(([, count]) => count > 0)
        .map(([label, count]) => (
          <div key={label} className="flex justify-between gap-2">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="tabular-nums">
              {count.toLocaleString(i18n.locale)}
            </dd>
          </div>
        ))}
    </dl>
  );
}

/** What a backup says it does not hold. */
export function BackupLeftOut({ leftOut }: { leftOut: LeftOut[] }) {
  const { t } = useLingui();
  if (leftOut.length === 0) return null;
  const label = ({ what, count }: LeftOut) => {
    switch (what) {
      case "sensitiveNotes":
        return t`Sensitive meetings: ${count}`;
      case "trashedNotes":
        return t`Notes in the Trash: ${count}`;
      case "capturesElsewhere":
        return t`Captures saved in your own folders: ${count}`;
      case "unreadableFiles":
        return t`Files that could not be read: ${count}`;
      default:
        return `${what}: ${count}`;
    }
  };

  return (
    <p className="text-muted-foreground text-xs">
      {t`Not in the backup:`} {leftOut.map(label).join(" · ")}
    </p>
  );
}
