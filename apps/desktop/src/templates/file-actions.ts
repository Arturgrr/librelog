import { useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  parseTemplateFile,
  serializeTemplateFile,
  TemplateFileError,
  templateFileName,
  uniqueTemplateTitle,
} from "./files";
import { type UserTemplate, useCreateTemplate } from "./queries";

export function useExportTemplateFile() {
  const { t } = useLingui();
  return useMutation({
    mutationFn: async (template: UserTemplate) => {
      const path = await save({
        defaultPath: templateFileName(template.title),
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!path) return false;
      const result = await fs2Commands.writeTextFile(
        path,
        serializeTemplateFile(template),
      );
      if (result.status === "error") throw new Error(result.error);
      return true;
    },
    onSuccess: (saved) => {
      if (saved) toast.success(t`Template exported.`);
    },
    onError: (error) => {
      const message = error.message;
      toast.error(t`The template could not be saved: ${message}`);
    },
  });
}

/** Adds the template in a picked file, numbering its title if it is taken. */
export function useImportTemplateFile({
  existingTitles,
  onImported,
}: {
  existingTitles: string[];
  onImported: (id: string) => void;
}) {
  const { t } = useLingui();
  const createTemplate = useCreateTemplate();
  return useMutation({
    mutationFn: async (file: File) => {
      const draft = parseTemplateFile(await file.text());
      return createTemplate({
        ...draft,
        title: uniqueTemplateTitle(draft.title, existingTitles),
      });
    },
    onSuccess: (id) => {
      if (id) onImported(id);
    },
    onError: (error) => {
      const reason = error instanceof TemplateFileError ? error.reason : null;
      toast.error(
        reason === "tooLarge"
          ? t`That file is too large to be a template.`
          : reason === "newerVersion"
            ? t`That template was exported by a newer version of Librelog. Update the app to import it.`
            : reason
              ? t`That file isn't a Librelog summary template.`
              : t`The template could not be imported.`,
      );
    },
  });
}
