import { useMemo } from "react";

import { useFolderPaths } from "./folders";

import { useLiveQuery } from "~/db";

type PeopleRow = { session_id: string; people: string };

/**
 * Who was in each note, lowercase names and emails, for finding a note by its
 * participants, and the folders, for finding a folder by its name.
 */
export const SESSION_PEOPLE_SQL = `
  SELECT p.session_id AS session_id,
    lower(group_concat(
      COALESCE(NULLIF(h.name, ''), p.display_name) || ' ' ||
      COALESCE(NULLIF(h.email, ''), p.email),
      ' '
    )) AS people
  FROM session_participants p
  LEFT JOIN humans h ON h.id = p.human_id AND h.deleted_at IS NULL
  WHERE p.deleted_at IS NULL AND p.source <> 'excluded'
  GROUP BY p.session_id
`;

export function useSessionPeopleAndFolders(enabled: boolean) {
  const { data } = useLiveQuery<PeopleRow, PeopleRow[]>({
    sql: SESSION_PEOPLE_SQL,
    enabled,
  });
  const folders = useFolderPaths();
  const people = useMemo(
    () => new Map((data ?? []).map((row) => [row.session_id, row.people])),
    [data],
  );
  return { people, folders };
}
