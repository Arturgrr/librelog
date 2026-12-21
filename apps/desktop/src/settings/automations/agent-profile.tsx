import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLanguageModel } from "~/ai/hooks";
import { updateAgentProfile } from "~/automations/agent-profile";
import { setSettingValues, useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * A profile of your work (priorities, people, projects, glossary) written
 * from your recent meetings, which AI agents read through Librelog's MCP
 * server. You can edit it; the next update starts from your edits.
 */
export function AgentProfileSection() {
  const { t, i18n } = useLingui();
  const model = useLanguageModel();
  const profile = useConfigValue("agent_profile_doc");
  const updatedAt = useConfigValue("agent_profile_updated_at");
  const auto = useConfigValue("agent_profile_auto_update");
  const setAuto = useSetSettingValue("agent_profile_auto_update");

  const update = useMutation({
    mutationFn: async () => {
      if (!model) throw new Error(t`Choose an AI model in Settings first.`);
      return updateAgentProfile({ model, current: profile });
    },
    onSuccess: (written) => {
      if (!written) toast(t`There are no meetings from the last month yet.`);
    },
    onError: (error) =>
      toast.error(t`The profile could not be updated`, {
        description: error.message,
      }),
  });

  const date = updatedAt ? new Date(updatedAt) : null;

  return (
    <section className="border-border flex flex-col gap-4 rounded-lg border p-5">
      <div className="flex flex-col gap-1">
        <h3 className="text-sm font-semibold">
          <Trans>Profile for AI agents</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Your AI model writes a short profile of your work from the last
            month of meetings: priorities, people, projects and a glossary.
            Agents connected to Librelog's MCP server read it with
            get_agent_profile. Sensitive and locked notes are left out, and you
            can edit it.
          </Trans>
        </p>
      </div>
      <SettingSwitchRow
        title={<Trans>Update every week</Trans>}
        description={
          <Trans>Rewrites the profile weekly while Librelog is open.</Trans>
        }
        checked={auto}
        onChange={setAuto}
      />
      <ProfileEditor key={updatedAt} profile={profile} />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-muted-foreground text-xs">
          {date && !Number.isNaN(date.getTime()) ? (
            <Trans>
              Updated{" "}
              {new Intl.DateTimeFormat(i18n.locale, {
                dateStyle: "medium",
                timeStyle: "short",
              }).format(date)}
            </Trans>
          ) : (
            <Trans>Not written yet.</Trans>
          )}
        </p>
        <Button
          size="sm"
          variant="outline"
          disabled={!model || update.isPending}
          onClick={() => update.mutate()}
        >
          {update.isPending ? (
            <Trans>Updating…</Trans>
          ) : (
            <Trans>Update now</Trans>
          )}
        </Button>
      </div>
    </section>
  );
}

function ProfileEditor({ profile }: { profile: string }) {
  const { t } = useLingui();
  const form = useForm({
    defaultValues: { profile },
    onSubmit: async ({ value }) => {
      if (value.profile !== profile) {
        await setSettingValues({ agent_profile_doc: value.profile });
      }
    },
  });

  return (
    <form.Field name="profile">
      {(field) => (
        <Textarea
          aria-label={t`Profile for AI agents`}
          className="min-h-48 font-mono text-xs"
          value={field.state.value}
          placeholder={t`Not written yet. Use Update now to write it from your meetings.`}
          onChange={(event) => field.handleChange(event.target.value)}
          onBlur={() => void form.handleSubmit()}
        />
      )}
    </form.Field>
  );
}
