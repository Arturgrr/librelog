import { BackupRow } from "./backup-row";
import { DataLocationRow } from "./data-location";
import { DiskUsageRow } from "./disk-usage";
import { ExportLocationRow } from "./export-location";
import {
  LegacyMigrationCleanupRow,
  useLegacyMigrationCleanup,
} from "./legacy-cleanup";
import { SpreadsheetExportRow } from "./spreadsheet-export-row";

export function StorageSettingsRows() {
  const { visible } = useLegacyMigrationCleanup();

  return (
    <div className="flex flex-col gap-3">
      <DataLocationRow />
      <BackupRow />
      <ExportLocationRow />
      <SpreadsheetExportRow />
      <DiskUsageRow />
      {visible && <LegacyMigrationCleanupRow />}
    </div>
  );
}
