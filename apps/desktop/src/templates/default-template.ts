import { liveQueryClient } from "~/db";
import { loadInheritedDefaults } from "~/folders/defaults";
import { loadSessionFolders } from "~/folders/membership";
import { inFolder } from "~/folders/names";

/**
 * The template a note's folders ask for: the one of its main folder or the
 * closest above it, or else the template made for the most specific folder.
 */
export async function loadDefaultTemplateId(
  sessionId: string,
): Promise<string | null> {
  const [session] = await liveQueryClient.execute<{ folder_path: string }>(
    `SELECT folder_path FROM sessions WHERE id = ? AND deleted_at IS NULL`,
    [sessionId],
  );
  if (!session) return null;
  if (session.folder_path) {
    const folder = (await loadInheritedDefaults(session.folder_path))
      .reverse()
      .find(({ templateId }) => templateId);
    if (folder) return folder.templateId;
  }

  const templates = await liveQueryClient.execute<{
    id: string;
    folder_path: string;
  }>(`
    SELECT link.item_id AS id, link.folder_path
    FROM item_folders AS link
    JOIN templates AS template
      ON template.id = link.item_id AND template.deleted_at IS NULL
    WHERE link.item_type = 'template'
    ORDER BY length(link.folder_path) DESC, link.folder_path, link.item_id
  `);
  if (templates.length === 0) return null;
  const folders = await loadSessionFolders(sessionId);
  return (
    templates.find((template) => inFolder(folders, template.folder_path))?.id ??
    null
  );
}
