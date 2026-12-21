import type { ClientOptions } from "@tauri-apps/plugin-http";

export type NetworkProxyMode = "system" | "direct" | "custom";

type ProxyOption = NonNullable<ClientOptions["proxy"]>;

const LOOPBACK_HOSTS = ["localhost", "127.0.0.1", "[::1]"];

// The HTTP plugin has no "no proxy" switch, but naming any proxy turns off
// the system one, and a proxy every host is exempt from is never used.
const DIRECT: ProxyOption = {
  all: { url: "http://127.0.0.1:9", noProxy: "*" },
};

let current: { mode: NetworkProxyMode; url: string } = {
  mode: "system",
  url: "",
};

export function parseNetworkProxyMode(value: string): NetworkProxyMode {
  return value === "direct" || value === "custom" ? value : "system";
}

/** Follows the network setting; `NetworkProxySettings` calls it as it changes. */
export function setNetworkProxy(mode: NetworkProxyMode, url: string) {
  current = { mode, url: url.trim() };
}

export function isLoopbackUrl(url: URL) {
  return (
    (url.protocol === "http:" || url.protocol === "https:") &&
    LOOPBACK_HOSTS.includes(url.hostname)
  );
}

/**
 * The proxy option a request to `url` needs, or undefined to use the
 * system's. Servers on this computer (Ollama, LM Studio) are always reached
 * directly: on Windows the system proxy otherwise receives even localhost.
 */
export function proxyOptionFor(
  url: URL,
  { mode, url: proxyUrl } = current,
): ProxyOption | undefined {
  if (isLoopbackUrl(url) || mode === "direct") return DIRECT;
  if (mode === "custom" && proxyUrl) {
    return { all: { url: proxyUrl, noProxy: "localhost,127.0.0.1,::1" } };
  }
  return undefined;
}

/** `init` with the proxy option `input` needs, unchanged when it needs none. */
export function withNetworkProxy<T extends RequestInit & ClientOptions>(
  input: RequestInfo | URL | string,
  init: T | undefined,
): T | undefined {
  const url = new URL(input instanceof Request ? input.url : input);
  const proxy = proxyOptionFor(url);
  return proxy ? ({ ...init, proxy } as T) : init;
}
