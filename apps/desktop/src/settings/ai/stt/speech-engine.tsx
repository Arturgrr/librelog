import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { commands as localSttCommands } from "@anlg/plugin-local-stt";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { DetailSection } from "~/settings/ai/shared/provider-detail";
import { restartLocalSttEngine, setSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { localSttQueries } from "~/stt/useLocalSttModel";

const STT_DEVICES_QUERY_KEY = ["local-stt", "devices"] as const;

export const sttDevicesQuery = {
  queryKey: STT_DEVICES_QUERY_KEY,
  queryFn: async () => {
    const result = await localSttCommands.listSttDevices();
    if (result.status === "error") {
      throw new Error(result.error);
    }
    return result.data;
  },
};

// The values of `local_stt_device`, which the local STT plugin reads when it
// loads a model: "auto", "gpu" (the best GPU), "cpu", or "gpu:<device id>"
// for one GPU of several.
type DevicePreference = "auto" | "gpu" | "cpu" | `gpu:${string}`;

export function parseDevicePreference(stored: string): DevicePreference {
  if (stored === "gpu" || stored === "cpu") {
    return stored;
  }
  if (stored.startsWith("gpu:") && stored.length > 4) {
    return stored as `gpu:${string}`;
  }
  return "auto";
}

export function SpeechEngineSection() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const stored = useConfigValue("local_stt_device");
  const preference = parseDevicePreference(stored);

  const devices = useQuery(sttDevicesQuery);
  const refresh = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: STT_DEVICES_QUERY_KEY }),
      queryClient.invalidateQueries({ queryKey: ["stt-connection"] }),
      // A model's download is its lighter file when it runs on the CPU.
      queryClient.invalidateQueries({
        queryKey: localSttQueries.supportedModels().queryKey,
      }),
    ]);
  const choose = useMutation({
    mutationFn: async (device: DevicePreference) => {
      await setSettingValue("local_stt_device", device);
      await restartLocalSttEngine();
    },
    onSettled: refresh,
  });
  const retryGpu = useMutation({
    mutationFn: async () => {
      const result = await localSttCommands.forgetSttGpuFailures();
      if (result.status === "error") {
        throw new Error(result.error);
      }
      await restartLocalSttEngine();
    },
    onSettled: refresh,
  });

  const allDevices = devices.data ?? [];
  if (!allDevices.some((device) => device.kind === "gpu")) {
    return null;
  }

  const setAside =
    preference === "auto"
      ? allDevices.find((device) => device.kind === "gpu" && device.failed)
      : undefined;
  const setAsideName = setAside?.name;
  // With one GPU, "GPU" already means it; with several, each can be chosen.
  const gpus = allDevices.filter((device) => device.kind === "gpu");
  const choosable = gpus.length > 1 ? gpus : [];
  // A chosen GPU that is gone shows as "GPU": the plugin then uses the best.
  const selected =
    preference.startsWith("gpu:") &&
    !choosable.some((gpu) => `gpu:${gpu.id}` === preference)
      ? "gpu"
      : preference;
  const error = choose.error ?? retryGpu.error;

  return (
    <DetailSection title={<Trans>Speech engine</Trans>}>
      <div className="flex flex-wrap items-center gap-3">
        <Select
          value={selected}
          disabled={choose.isPending}
          onValueChange={(value) => choose.mutate(value as DevicePreference)}
        >
          <SelectTrigger
            aria-label={t`Speech engine`}
            className={choosable.length ? "w-56" : "w-28"}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="auto">
              <Trans>Auto</Trans>
            </SelectItem>
            <SelectItem value="gpu">
              {choosable.length ? <Trans>Best GPU</Trans> : <Trans>GPU</Trans>}
            </SelectItem>
            {choosable.map((gpu) => (
              <SelectItem key={gpu.id} value={`gpu:${gpu.id}`}>
                {gpu.name}
              </SelectItem>
            ))}
            <SelectItem value="cpu">
              <Trans>CPU</Trans>
            </SelectItem>
          </SelectContent>
        </Select>
        <span className="text-muted-foreground min-w-0 flex-1 text-xs">
          <Trans>
            Auto uses a GPU that works and falls back to the CPU. Changes apply
            the next time the model loads.
          </Trans>
        </span>
      </div>
      <ul aria-label={t`Devices`} className="text-faint flex flex-col text-xs">
        {allDevices.map((device) => (
          <li key={device.id}>
            {device.name} · {device.backend}
            {device.failed ? (
              <>
                {" · "}
                <Trans>set aside after a failure</Trans>
              </>
            ) : null}
          </li>
        ))}
      </ul>
      {setAsideName ? (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="text-muted-foreground min-w-0 flex-1">
            <Trans>
              Auto uses the CPU because {setAsideName} stopped responding.
            </Trans>
          </span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={retryGpu.isPending}
            onClick={() => retryGpu.mutate()}
          >
            <Trans>Try GPU again</Trans>
          </Button>
        </div>
      ) : null}
      {error ? (
        <span role="alert" className="text-danger text-xs">
          {error.message}
        </span>
      ) : null}
    </DetailSection>
  );
}
