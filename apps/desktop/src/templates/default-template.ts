import { liveQueryClient } from "~/db";
import { loadInheritedDefaults } from "~/folders/defaults";
import { isUnderTag } from "~/tags/names";
import { loadSessionTags } from "~/tags/queries";

/**
 * The template a note's folder or tags ask for: the closest folder that has
 * one, or else the template made for the most specific of the note's tags.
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
    tag: string;
  }>(`
    SELECT link.item_id AS id, tag.name AS tag
    FROM item_tags AS link
    JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
    JOIN templates AS template
      ON template.id = link.item_id AND template.deleted_at IS NULL
    WHERE link.item_type = 'template'
    ORDER BY length(tag.name) DESC, tag.name, link.item_id
  `);
  if (templates.length === 0) return null;
  const tags = await loadSessionTags(sessionId);
  return (
    templates.find((template) =>
      tags.some((tag) => isUnderTag(tag, template.tag)),
    )?.id ?? null
  );
}
