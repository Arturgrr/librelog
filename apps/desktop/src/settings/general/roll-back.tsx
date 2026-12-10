import { Trans } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands as updaterCommands,
  type PreviousVersion,
} from "@anlg/plugin-updater2";
import { Button } from "@anlg/ui/components/ui/button";

import { liveQueryClient } from "~/db";
import { isAppStoreBuild } from "~/shared/app-store";

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
) {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * The newest migration applied to the database, which this build knows,
 * and the oldest migration a build must know to open it.
 */
async function readSchema() {
  const [row] = await liveQueryClient.execute<{
    applied: number | null;
    floor: number | null;
  }>(
    `SELECT
       (SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1) AS applied,
       (SELECT min_supported_version FROM _anlg_schema_compat WHERE id = 0) AS floor`,
  );
  return { applied: row?.applied ?? 0, floor: row?.floor ?? 0 };
}

/** Tells the next version which database this one can open. */
export async function noteSchemaForRollBack() {
  const { applied } = await readSchema();
  if (applied > 0) unwrap(await updaterCommands.noteSchema(applied));
}

/**
 * Whether `previous` can open the database as it is now: only a migration
 * marked breaking raises the floor, and a build that didn't record its
 * migrations is trusted only while none ever did.
 */
export function canOpenDatabase(previous: PreviousVersion, floor: number) {
  return floor <= (previous.schema ?? 0);
}

/**
 * "Go back to <version>": reinstalls the version this update replaced,
 * from its signed release, where the app replaces itself.
 */
export function RollBackSetting() {
  const [confirming, setConfirming] = useState(false);
  const previous = useQuery({
    queryKey: ["updater", "previous-version"],
    queryFn: async () => unwrap(await updaterCommands.previousVersion()),
    enabled: !isAppStoreBuild(),
  });
  const schema = useQuery({
    queryKey: ["updater", "schema"],
    queryFn: readSchema,
    enabled: !!previous.data,
  });
  const rollBack = useMutation({
    mutationFn: async (version: string) =>
      unwrap(await updaterCommands.rollBack(version)),
  });

  const target = previous.data;
  if (!target || !schema.data) return null;
  const version = target.version;
  const compatible = canOpenDatabase(target, schema.data.floor);

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        {confirming ? (
          <>
            <Button
              variant="destructive"
              disabled={rollBack.isPending}
              onClick={() => rollBack.mutate(version)}
            >
              {rollBack.isPending ? (
                <Trans>Downloading {version}…</Trans>
              ) : (
                <Trans>Go back and restart</Trans>
              )}
            </Button>
            <Button
              variant="ghost"
              disabled={rollBack.isPending}
              onClick={() => setConfirming(false)}
            >
              <Trans>Cancel</Trans>
            </Button>
          </>
        ) : (
          <Button
            variant="outline"
            disabled={!compatible}
            onClick={() => setConfirming(true)}
          >
            <Trans>Go back to {version}</Trans>
          </Button>
        )}
      </div>
      <p className="text-muted-foreground text-xs">
        {!compatible ? (
          <Trans>
            Librelog {version} can't open your notes since this version changed
            how they're stored, so it can't go back.
          </Trans>
        ) : confirming ? (
          <Trans>
            Librelog downloads {version} from its release, checks its signature,
            replaces this version and restarts. Your notes stay as they are.
            Turn off automatic updates in General if you don't want this version
            installed again.
          </Trans>
        ) : (
          <Trans>
            If this version gives you trouble, reinstall {version}, the one it
            replaced.
          </Trans>
        )}
      </p>
      {rollBack.isError && (
        <p role="alert" className="text-destructive text-xs">
          {rollBack.error.message}
        </p>
      )}
    </div>
  );
}
