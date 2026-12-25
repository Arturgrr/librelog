import { t } from "@lingui/core/macro";
import { Trans } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import { commands as openerCommands } from "@anlg/plugin-opener2";
import { ArrowSquareOut, WarningCircle } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";

import { AutomationLastRunLine } from "~/settings/automations/starter-config";
import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import { docsUrl } from "~/shared/links";
import { managedValue } from "~/shared/managed-policy";

const HOOKS_GUIDE_URL = docsUrl("agents/hooks");

// App Store builds are sandboxed and cannot run the user's commands.
export function HooksSection() {
  const enabled = useConfigValue("external_hooks_enabled");
  const setEnabled = useSetSettingValue("external_hooks_enabled");

  if (isAppStoreBuild()) return null;

  return (
    <section className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-4">
        <h2 className="font-sans text-lg font-semibold">{t`Hooks`}</h2>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => void openerCommands.openUrl(HOOKS_GUIDE_URL, null)}
        >
          {t`Guide`}
          <ArrowSquareOut className="size-3.5" />
        </Button>
      </div>
      <p className="text-danger flex items-start gap-1.5 text-xs">
        <WarningCircle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        <span className="min-w-0">
          <Trans>
            These commands run on your computer with your permissions, and can
            read, change or send anything you can. Only add commands you wrote
            or trust.
          </Trans>
        </span>
      </p>
      <SettingSwitchRow
        title={t`Run commands before and after meetings and dictations`}
        description={t`Each command runs in your system shell. A command that runs longer than the time limit is stopped, with everything it started.`}
        managed={managedValue("external_hooks_enabled") !== undefined}
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && <HookCommands />}
    </section>
  );
}

const HOOK_FIELDS = [
  "hook_before_meeting",
  "hook_after_meeting",
  "hook_before_dictation",
  "hook_after_dictation",
] as const;

function HookCommands() {
  const beforeMeeting = useConfigValue("hook_before_meeting");
  const afterMeeting = useConfigValue("hook_after_meeting");
  const beforeDictation = useConfigValue("hook_before_dictation");
  const afterDictation = useConfigValue("hook_after_dictation");
  const timeout = useConfigValue("hook_timeout_seconds");
  const setValues = useSetSettingValues();
  const form = useForm({
    defaultValues: {
      hook_before_meeting: beforeMeeting,
      hook_after_meeting: afterMeeting,
      hook_before_dictation: beforeDictation,
      hook_after_dictation: afterDictation,
      timeout: String(timeout),
    },
    onSubmit: ({ value }) => {
      setValues({
        hook_before_meeting: value.hook_before_meeting.trim(),
        hook_after_meeting: value.hook_after_meeting.trim(),
        hook_before_dictation: value.hook_before_dictation.trim(),
        hook_after_dictation: value.hook_after_dictation.trim(),
        hook_timeout_seconds: Number(value.timeout),
      });
      toast.success(t`Hooks saved`);
    },
  });
  const labels: Record<(typeof HOOK_FIELDS)[number], string> = {
    hook_before_meeting: t`When a meeting starts recording`,
    hook_after_meeting: t`When a meeting stops recording`,
    hook_before_dictation: t`When a dictation starts`,
    hook_after_dictation: t`When a dictation ends (its text on standard input)`,
  };

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <p className="text-muted-foreground text-xs">
        <Trans>
          Commands get LIBRELOG_EVENT, and LIBRELOG_MEETING_ID and
          LIBRELOG_MEETING_TITLE for meetings or LIBRELOG_APP for dictations.
          Leave a field empty to run nothing. Librelog doesn't wait for them,
          and never runs them for sensitive meetings.
        </Trans>
      </p>
      {HOOK_FIELDS.map((name) => (
        <form.Field key={name} name={name}>
          {(field) => (
            <label className="flex flex-col gap-1 text-sm font-medium">
              {labels[name]}
              <Input
                className="h-7 font-mono text-xs"
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                value={field.state.value}
                placeholder={
                  name === "hook_after_dictation"
                    ? "~/bin/save-dictation.sh"
                    : undefined
                }
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
      ))}
      <form.Field
        name="timeout"
        validators={{
          onChange: ({ value }) => {
            const number = Number(value);
            return Number.isInteger(number) && number >= 1 && number <= 600
              ? undefined
              : t`Use 1 to 600 seconds.`;
          },
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-1 text-sm font-medium">
            <Trans>Time limit (seconds)</Trans>
            <Input
              className="h-7 w-32"
              inputMode="numeric"
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
            {field.state.meta.errors[0] && (
              <span className="text-destructive text-xs font-normal">
                {field.state.meta.errors[0]}
              </span>
            )}
          </label>
        )}
      </form.Field>
      <form.Subscribe selector={(state) => state.canSubmit}>
        {(canSubmit) => (
          <div>
            <Button
              type="submit"
              size="sm"
              variant="outline"
              disabled={!canSubmit}
            >
              <Trans>Save</Trans>
            </Button>
          </div>
        )}
      </form.Subscribe>
      <AutomationLastRunLine settingKey="external_hooks_last_run" />
    </form>
  );
}
