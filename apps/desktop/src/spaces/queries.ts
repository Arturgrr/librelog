import type { SpaceRole } from "@anlg/plugin-server";

import { liveQueryClient, useLiveQuery } from "~/db";

/** A company or group whose notes this computer keeps next to the personal ones. */
export type Team = {
  spaceId: string;
  connectionId: string;
  name: string;
  role: SpaceRole;
  memberCount: number;
  /** The folder that holds the team's notes. */
  rootFolder: string;
  /** Whose models handle its notes: the team server's, or the person's own. */
  models: "team" | "own";
  lastSyncAt: number | null;
  lastError: string | null;
};

/**
 * Where a note lives. `spaceId` is null for a personal one; a team this
 * computer left keeps its id here, without a `team`.
 */
export type NoteSpace = {
  spaceId: string | null;
  team: Team | null;
  /** Still only on this computer. */
  held: boolean;
};

export const PERSONAL: NoteSpace = { spaceId: null, team: null, held: false };

type TeamRow = {
  space_id: string;
  connection_id: string;
  name: string;
  role: string;
  member_count: number;
  root_folder: string;
  models: string;
  last_sync_at: number | null;
  last_error: string | null;
};

type NoteSpaceRow = Partial<TeamRow> & { home_id: string; held: number };

const TEAM_COLUMNS = `
  team.space_id, team.connection_id, team.name, team.role, team.member_count,
  team.root_folder, team.models, team.last_sync_at, team.last_error
`;

const TEAMS_SQL = `
  SELECT ${TEAM_COLUMNS} FROM team_spaces AS team ORDER BY team.created_at, team.space_id
`;

const NOTE_SPACE_SQL = `
  SELECT home.space_id AS home_id, home.held, ${TEAM_COLUMNS}
  FROM session_spaces AS home
  LEFT JOIN team_spaces AS team ON team.space_id = home.space_id
  WHERE home.session_id = ?
`;

/** SQL that is true when two notes, given as id expressions, share a space. */
export function sameSpaceSql(left: string, right: string): string {
  const space = (id: string) =>
    `COALESCE((SELECT space_id FROM session_spaces WHERE session_id = ${id}), '')`;
  return `${space(left)} = ${space(right)}`;
}

function toTeam(row: TeamRow): Team {
  return {
    spaceId: row.space_id,
    connectionId: row.connection_id,
    name: row.name,
    role: row.role as SpaceRole,
    memberCount: Number(row.member_count),
    rootFolder: row.root_folder,
    models: row.models === "own" ? "own" : "team",
    lastSyncAt: row.last_sync_at,
    lastError: row.last_error,
  };
}

function toNoteSpace(rows: NoteSpaceRow[]): NoteSpace {
  const row = rows[0];
  if (!row) return PERSONAL;
  return {
    spaceId: row.home_id,
    team: row.space_id ? toTeam(row as TeamRow) : null,
    held: Boolean(Number(row.held)),
  };
}

const NO_TEAMS: Team[] = [];

export function useTeams(): Team[] {
  const { data = NO_TEAMS } = useLiveQuery<TeamRow, Team[]>({
    sql: TEAMS_SQL,
    mapRows: (rows) => rows.map(toTeam),
  });
  return data;
}

export async function loadTeams(): Promise<Team[]> {
  return (await liveQueryClient.execute<TeamRow>(TEAMS_SQL)).map(toTeam);
}

/** Where a note lives; null while that is not known yet. */
export function useNoteSpace(sessionId: string | undefined): NoteSpace | null {
  const { data, isLoading } = useLiveQuery<NoteSpaceRow, NoteSpace>({
    sql: NOTE_SPACE_SQL,
    params: [sessionId ?? ""],
    enabled: Boolean(sessionId),
    mapRows: toNoteSpace,
  });
  if (!sessionId) return PERSONAL;
  return data ?? (isLoading ? null : PERSONAL);
}

export async function loadNoteSpace(sessionId: string): Promise<NoteSpace> {
  return toNoteSpace(
    await liveQueryClient.execute<NoteSpaceRow>(NOTE_SPACE_SQL, [sessionId]),
  );
}

export function isInFolder(path: string, folder: string): boolean {
  return path === folder || path.startsWith(`${folder}/`);
}

/** The team whose notes live in `path`, or null for a personal folder. */
export function teamOfFolder(
  teams: readonly Team[],
  path: string | null | undefined,
): Team | null {
  if (!path) return null;
  return teams.find((team) => isInFolder(path, team.rootFolder)) ?? null;
}
