import { Trans } from "@lingui/react/macro";

import { BackupRow } from "./backup-row";
import { DataLocationRow } from "./data-location";
import { DiskUsageRow } from "./disk-usage";
import { ExportLocationRow } from "./export-location";
import {
  LegacyMigrationCleanupRow,
  useLegacyMigrationCleanup,
} from "./legacy-cleanup";
import { SpreadsheetExportRow } from "./spreadsheet-export-row";

export function StorageSettingsView() {
  const { visible } = useLegacyMigrationCleanup();

  return (
    <div>
      <h2 className="mb-4 font-sans text-lg font-semibold">
        <Trans>Storage</Trans>
      </h2>
      <div className="flex flex-col gap-3">
        <DataLocationRow />
        <BackupRow />
        <ExportLocationRow />
        <SpreadsheetExportRow />
        <DiskUsageRow />
        {visible && <LegacyMigrationCleanupRow />}
      </div>
    </div>
  );
}
