import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import { commands as localStt } from "@anlg/plugin-local-stt";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { parseNetworkProxyMode, setNetworkProxy } from "~/shared/network-proxy";

/**
 * Hands the network setting to the webview's requests and to the native
 * model downloads. A change applies it again.
 */
export function NetworkProxyLifecycle() {
  const mode = parseNetworkProxyMode(useConfigValue("network_proxy"));
  const url = useConfigValue("network_proxy_url");
  return <ApplyNetworkProxy key={`${mode}\n${url}`} mode={mode} url={url} />;
}

function ApplyNetworkProxy({
  mode,
  url,
}: {
  mode: ReturnType<typeof parseNetworkProxyMode>;
  url: string;
}) {
  useMountEffect(() => {
    setNetworkProxy(mode, url);
    void localStt
      .setNetworkProxy(mode, url.trim() || null)
      .then((result) => {
        if (result.status === "error") console.error(result.error);
      })
      .catch(console.error);
  });
  return null;
}

function isValidProxyUrl(value: string) {
  try {
    const url = new URL(value.trim());
    return (
      ["http:", "https:", "socks5:", "socks5h:"].includes(url.protocol) &&
      !!url.hostname
    );
  } catch {
    return false;
  }
}

export function NetworkProxySetting() {
  const { t } = useLingui();
  const mode = parseNetworkProxyMode(useConfigValue("network_proxy"));
  const storedUrl = useConfigValue("network_proxy_url");
  const setMode = useSetSettingValue("network_proxy");
  const setUrl = useSetSettingValue("network_proxy_url");
  const form = useForm({
    defaultValues: { url: storedUrl },
    onSubmit: ({ value }) => {
      if (value.url.trim() !== storedUrl) setUrl(value.url.trim());
    },
  });

  return (
    <SettingRow
      id="network-proxy"
      title={<Trans>Network proxy</Trans>}
      description={
        <Trans>
          How Librelog reaches cloud AI providers and downloads models. AI
          running on this computer, such as Ollama or LM Studio, is always
          reached directly.
        </Trans>
      }
    >
      {(labelProps) => (
        <div className="flex flex-col items-end gap-2">
          <Select value={mode} onValueChange={setMode}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="system">{t`System proxy`}</SelectItem>
              <SelectItem value="direct">{t`Direct connection`}</SelectItem>
              <SelectItem value="custom">{t`Custom proxy`}</SelectItem>
            </SelectContent>
          </Select>
          {mode === "custom" && (
            <form.Field
              name="url"
              validators={{
                onChange: ({ value }) =>
                  isValidProxyUrl(value)
                    ? undefined
                    : t`Use an address such as http://proxy.example.com:3128.`,
              }}
            >
              {(field) => (
                <>
                  <Input
                    aria-label={t`Proxy address`}
                    className={SETTING_CONTROL_CLASS}
                    placeholder="http://proxy.example.com:3128"
                    value={field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                    onBlur={() => {
                      if (field.state.meta.errors.length === 0) {
                        void form.handleSubmit();
                      }
                    }}
                  />
                  {field.state.meta.errors[0] && (
                    <span className="text-destructive text-xs">
                      {field.state.meta.errors[0]}
                    </span>
                  )}
                </>
              )}
            </form.Field>
          )}
        </div>
      )}
    </SettingRow>
  );
}
