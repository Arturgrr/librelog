import { Trans, useLingui } from "@lingui/react/macro";

import { PRIVATE_DATA_KINDS, type PrivateDataKind } from "~/ai/private-data";
import { useSetSettingValues } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";

/** The chosen kinds, for showing: sending reads the setting strictly instead. */
function shownKinds(value: string): PrivateDataKind[] {
  try {
    const parsed = JSON.parse(value) as unknown;
    return PRIVATE_DATA_KINDS.filter(
      (kind) => Array.isArray(parsed) && parsed.includes(kind),
    );
  } catch {
    return [];
  }
}

export function PrivateDataSettings({ value }: { value: string }) {
  const { t } = useLingui();
  const setSettingValues = useSetSettingValues();
  const chosen = shownKinds(value);
  const row = (kind: PrivateDataKind) => ({
    checked: chosen.includes(kind),
    onChange: (next: boolean) =>
      setSettingValues({
        privacy_redact_kinds: JSON.stringify(
          PRIVATE_DATA_KINDS.filter((other) =>
            other === kind ? next : chosen.includes(other),
          ),
        ),
      }),
  });

  return (
    <section className="flex flex-col gap-4">
      <div>
        <h2 className="mb-1 text-base font-medium">
          <Trans>Private data sent to online services</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Librelog finds these on this computer and sends a label such as
            [CARD 1] instead, to AI providers, webhooks and connected agents. In
            summaries, chat and dictation you still see the real value. Models
            that run on this computer get the text as it is.
          </Trans>
        </p>
      </div>
      <SettingSwitchRow
        id="hide-private-cards"
        title={t`Cards and bank accounts`}
        description={t`Card numbers, security codes and IBANs.`}
        {...row("cards")}
      />
      <SettingSwitchRow
        id="hide-private-documents"
        title={t`Personal documents`}
        description={t`CPF, CNPJ, RG, CNH, passport, US Social Security number and similar.`}
        {...row("documents")}
      />
      <SettingSwitchRow
        id="hide-private-secrets"
        title={t`Passwords and keys`}
        description={t`API keys, tokens, PINs and what follows "my password is".`}
        {...row("secrets")}
      />
      <SettingSwitchRow
        id="hide-private-emails"
        title={t`Email addresses`}
        description={t`The AI then can't tell people or companies apart by their address.`}
        {...row("emails")}
      />
      <SettingSwitchRow
        id="hide-private-phones"
        title={t`Phone numbers`}
        {...row("phones")}
      />
      <p className="text-muted-foreground text-xs">
        <Trans>
          No detector finds everything. Names, addresses, images and the audio
          sent to an online transcription service are not covered. For a meeting
          that must stay private, use models that run on this computer.
        </Trans>
      </p>
    </section>
  );
}
