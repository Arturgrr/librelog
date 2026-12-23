import { Trans } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as permissions } from "@anlg/plugin-permissions";
import { Button } from "@anlg/ui/components/ui/button";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Reads the window from its picture when accessibility can't. */
export function DictationScreenTextSetting() {
  const checked = useConfigValue("dictation_context_ocr");
  const setChecked = useSetSettingValue("dictation_context_ocr");
  return (
    <>
      <SettingSwitchRow
        id="read-screen-pictures"
        title={<Trans>Read apps that hide their text</Trans>}
        description={
          <Trans>
            When an app gives Librelog no text to read, such as a remote desktop
            or a canvas editor, takes a picture of its window and reads the text
            from it on this computer, under the same rules as above. The picture
            is never kept or sent.
          </Trans>
        }
        checked={checked}
        onChange={setChecked}
      />
      {checked && <ScreenTextStatus />}
    </>
  );
}

/** What is missing to read text from pictures of the screen, if anything. */
export function ScreenTextStatus() {
  const support = useQuery({
    queryKey: ["screen-text-support"],
    queryFn: () => dictation.screenTextSupport(),
    refetchOnWindowFocus: true,
  });
  const allow = useMutation({
    mutationFn: () => permissions.requestPermission("screenRecording"),
    onSettled: () => support.refetch(),
  });
  if (!support.data || support.data.type === "ready") return null;
  return (
    <div
      className="border-border flex flex-col items-start gap-2 border-l-2 pl-4"
      role="status"
    >
      <p className="text-muted-foreground text-xs">
        {support.data.type === "needsPermission" ? (
          <Trans>
            Reading pictures of windows needs the Screen Recording permission.
          </Trans>
        ) : (
          localizeExternalMessage(support.data.message)
        )}
      </p>
      {support.data.type === "needsPermission" && (
        <Button
          variant="outline"
          size="sm"
          disabled={allow.isPending}
          onClick={() => allow.mutate()}
        >
          <Trans>Allow Screen Recording</Trans>
        </Button>
      )}
    </div>
  );
}
