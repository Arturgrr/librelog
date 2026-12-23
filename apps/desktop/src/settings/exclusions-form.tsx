import { useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import type { ReactNode } from "react";

import { Textarea } from "@anlg/ui/components/ui/textarea";

import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

const MAX_EXCLUSIONS = 200;

/** The apps and websites a setting keeps out, one per line. */
export function ExclusionsForm({
  setting,
  title,
  description,
  unreadable,
  apps,
  websites,
}: {
  setting: "dictation_context_exclusions" | "screen_history_exclusions";
  title: ReactNode;
  description: ReactNode;
  /** Said when the stored list can't be read. */
  unreadable: ReactNode;
  apps: ReactNode;
  websites: ReactNode;
}) {
  const { t } = useLingui();
  const stored = useConfigValue(setting);
  const setStored = useSetSettingValue(setting);
  const form = useForm({
    defaultValues: {
      apps: (stored?.apps ?? []).join("\n"),
      websites: (stored?.websites ?? []).join("\n"),
    },
    onSubmit: ({ value }) => {
      const next = JSON.stringify({
        apps: lines(value.apps),
        websites: lines(value.websites),
      });
      setStored(next);
    },
  });
  const save = () => void form.handleSubmit();

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        save();
      }}
    >
      <div>
        <h3 className="mb-1 text-sm font-medium">{title}</h3>
        <p className="text-muted-foreground text-xs">{description}</p>
      </div>
      {stored === null && (
        <p role="alert" className="text-destructive text-xs">
          {unreadable}
        </p>
      )}
      <form.Field name="apps">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>{apps}</span>
            <Textarea
              value={field.state.value}
              placeholder={t`One app name or bundle ID per line`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
      <form.Field name="websites">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>{websites}</span>
            <Textarea
              value={field.state.value}
              placeholder={t`One domain per line, like bank.example`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
    </form>
  );
}

function lines(value: string) {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .slice(0, MAX_EXCLUSIONS);
}
