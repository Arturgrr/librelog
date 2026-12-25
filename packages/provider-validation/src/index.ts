import { sha256 } from "js-sha256";

export type ProviderCredential = {
  type?: "stt" | "llm";
  provider: string;
  baseUrl: string;
  apiKey: string;
};

type CredentialFetch = (url: string, init: RequestInit) => Promise<Response>;
const verified = new WeakMap<CredentialFetch, Map<string, number>>();

const ERROR_MESSAGES = {
  invalid_api_key: "Enter a valid API key.",
  invalid_base_url: "Enter a valid base URL.",
  base_url_has_credentials:
    "Enter a base URL without credentials or query parameters.",
  insecure_base_url: "Use HTTPS for provider credentials.",
  key_rejected:
    "The provider rejected this key or its permissions. Check the key and try again.",
  rate_limited:
    "The provider is rate limiting verification. Try again shortly.",
  base_url_not_found:
    "Nothing answered at this base URL. Check that it’s the provider’s API base URL.",
  provider_error:
    "The provider couldn’t check this key right now. Try again shortly.",
  unconfirmed:
    "The provider did not confirm this key. Check the key and connection.",
  verification_unsupported:
    "This endpoint doesn’t support API key verification. Use an authenticated model-list endpoint.",
  network: "Couldn’t verify this key. Check your connection and try again.",
} as const;

export type ProviderCredentialErrorCode = keyof typeof ERROR_MESSAGES;

export class ProviderCredentialError extends Error {
  readonly code: ProviderCredentialErrorCode;
  readonly retryable: boolean;

  constructor(code: ProviderCredentialErrorCode, retryable = false) {
    super(ERROR_MESSAGES[code]);
    this.code = code;
    this.retryable = retryable;
  }
}

const OPENAI_ENDPOINT =
  /\/(?:chat\/completions|completions|responses|models|embeddings|audio\/(?:transcriptions|translations|speech))$/;
const ENDPOINTS: Record<string, RegExp> = {
  anthropic: /\/(?:messages(?:\/count_tokens|\/batches)?|models|complete)$/,
  google_generative_ai: /\/(?:openai|models)(?:\/.*)?$/,
  azure_openai: /\/(?:deployments(?:\/.*)?|v1(?:\/.*)?|models)$/,
  deepgram: /\/(?:listen|projects)$/,
};
// Speech providers whose APIs follow OpenAI's /audio/transcriptions layout.
const OPENAI_COMPATIBLE_STT = new Set([
  "openai",
  "openrouter",
  "groq",
  "xai",
  "together",
  "siliconflow",
  "zai",
  "mistral",
  "aquavoice",
  "meta",
  "scaleway",
  "tinfoil",
]);
const NON_OPENAI_LLM = new Set(["claude", "builtin", "apple_foundation"]);
// The API root of a well-known host pasted without its version path, for
// providers whose request layout is known.
const DEFAULT_PATHS: Record<string, string> = {
  "api.anthropic.com": "/v1",
  "api.openai.com": "/v1",
  "openrouter.ai": "/api/v1",
  "api.groq.com": "/openai/v1",
  "api.mistral.ai": "/v1",
  "api.x.ai": "/v1",
  "api.together.xyz": "/v1",
  "api.fireworks.ai": "/inference/v1",
  "api.cerebras.ai": "/v1",
  "generativelanguage.googleapis.com": "/v1beta",
};

// People paste request URLs copied from provider docs and other apps (such as
// Anthropic's /v1/messages). Requests and verification append their own
// endpoint paths, so only the API root may be stored.
export function normalizeProviderBaseUrl(
  type: "stt" | "llm" | undefined,
  provider: string,
  baseUrl: string,
): string {
  let text = baseUrl.trim();
  if (!text) return "";
  if (
    !/^[a-z][a-z\d+.-]*:/i.test(text) &&
    /^[\w-]+(?:\.[\w-]+)+(?::\d+)?(?:\/|$)/.test(text)
  )
    text = `https://${text}`;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return text;
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") return text;

  let path = url.pathname.replace(/\/+$/, "");
  const endpoint =
    ENDPOINTS[provider] ??
    (type === "stt"
      ? OPENAI_COMPATIBLE_STT.has(provider)
        ? OPENAI_ENDPOINT
        : undefined
      : NON_OPENAI_LLM.has(provider)
        ? undefined
        : OPENAI_ENDPOINT);
  const stripped = endpoint ? path.replace(endpoint, "") : path;
  if (stripped !== path) {
    path = stripped;
    // A query or fragment belonged to the pasted request (an Azure
    // api-version, a Gemini ?key=), never to the base URL.
    url.search = "";
    url.hash = "";
  }
  if (!path && endpoint) path = DEFAULT_PATHS[url.hostname] ?? "";
  const userinfo =
    url.username || url.password
      ? `${url.username}${url.password ? `:${url.password}` : ""}@`
      : "";
  return `${url.protocol}//${userinfo}${url.host}${path}${url.search}${url.hash}`;
}

export function providerCredentialIdentity(credential: ProviderCredential) {
  return sha256(JSON.stringify(credential));
}

export function usesDeferredProviderAuthentication(
  type: "stt" | "llm" | undefined,
  provider: string,
) {
  return (
    type === "stt" &&
    [
      "custom",
      "inworld",
      "gradium",
      "modulate",
      "alebex",
      "nvidia",
      "amazon_bedrock",
      // No key-check endpoint that answers like an OpenAI /models route.
      "fishaudio",
      "sarvam",
      "zoom_scribe",
    ].includes(provider)
  );
}

export async function verifyProviderCredentials(
  credential: ProviderCredential,
  fetcher: CredentialFetch,
  signal?: AbortSignal,
): Promise<void> {
  const apiKey = credential.apiKey.trim();
  credential = {
    ...credential,
    baseUrl: normalizeProviderBaseUrl(
      credential.type,
      credential.provider,
      credential.baseUrl,
    ),
  };
  if (
    (!apiKey &&
      !(credential.type === "stt" && credential.provider === "nvidia")) ||
    apiKey.length > 8192 ||
    /[\r\n]/.test(apiKey)
  )
    throw new ProviderCredentialError("invalid_api_key");
  let base: URL;
  try {
    base = new URL(credential.baseUrl);
  } catch {
    throw new ProviderCredentialError("invalid_base_url");
  }
  if (base.username || base.password || base.search || base.hash)
    throw new ProviderCredentialError("base_url_has_credentials");
  if (
    base.protocol !== "https:" &&
    !(
      base.protocol === "http:" &&
      ["localhost", "127.0.0.1", "[::1]"].includes(base.hostname)
    )
  )
    throw new ProviderCredentialError("insecure_base_url");

  signal?.throwIfAborted();
  // These providers have no shared read-only credential probe.
  // Authenticate on the native session or transcription request instead.
  if (usesDeferredProviderAuthentication(credential.type, credential.provider))
    return;

  const identity = providerCredentialIdentity({ ...credential, apiKey });
  const recent = verified.get(fetcher) ?? new Map<string, number>();
  verified.set(fetcher, recent);
  if ((recent.get(identity) ?? 0) > Date.now()) return;

  const controller = new AbortController();
  const abort = () => controller.abort();
  signal?.throwIfAborted();
  signal?.addEventListener("abort", abort, { once: true });
  const timer = setTimeout(abort, 8_000);
  try {
    const request = credentialRequest({ ...credential, apiKey });
    const response = await fetcher(request.url, {
      ...request.init,
      signal: controller.signal,
      redirect: "error",
    });
    if (response.status === 403 && request.forbiddenProvesKey) {
      await response.body?.cancel();
    } else {
      if (response.status === 401 || response.status === 403) {
        await response.body?.cancel();
        throw new ProviderCredentialError("key_rejected");
      }
      if (!response.ok) {
        await response.body?.cancel();
        throw statusError(response.status);
      }
      const body = await readResponse(response, request.plainText);
      if (!request.accept(body))
        throw new ProviderCredentialError("unconfirmed");
    }

    // A public model catalog cannot prove that credentials work. Gateways must
    // also reject an invalid credential before their model response is trusted.
    if (request.checkAuthentication) {
      const control = credentialRequest({
        ...credential,
        apiKey: "librelog-invalid-key-verification",
      });
      const rejected = await fetcher(control.url, {
        ...control.init,
        signal: controller.signal,
        redirect: "error",
      });
      await rejected.body?.cancel();
      if (rejected.status !== 401 && rejected.status !== 403) {
        if (!rejected.ok) throw statusError(rejected.status);
        throw new ProviderCredentialError("verification_unsupported");
      }
    }
    controller.signal.throwIfAborted();
    // Saving and refreshing availability use the same proof, without retaining
    // raw credentials or turning a temporary network failure into a lost setup.
    recent.set(identity, Date.now() + 60_000);
    if (recent.size > 128) recent.delete(recent.keys().next().value!);
  } catch (error) {
    if (error instanceof ProviderCredentialError) throw error;
    throw new ProviderCredentialError("network", true);
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", abort);
  }
}

function statusError(status: number) {
  if (status === 429) return new ProviderCredentialError("rate_limited", true);
  // No such endpoint: the base URL points somewhere other than the API root.
  if ([404, 405, 410].includes(status))
    return new ProviderCredentialError("base_url_not_found");
  return new ProviderCredentialError("provider_error", true);
}

function credentialRequest({ provider, baseUrl, apiKey }: ProviderCredential) {
  const base = baseUrl.replace(/\/+$/, "");
  const origin = new URL(base).origin;
  let url = `${base}/models`;
  let headers: Record<string, string> = { Authorization: `Bearer ${apiKey}` };
  let method = "GET";
  let body: string | undefined;
  let checkAuthentication = false;
  let plainText = false;
  let forbiddenProvesKey = false;
  let accept = (value: unknown) => {
    const data = record(value);
    return (
      !data.error && (Array.isArray(data.data) || Array.isArray(data.models))
    );
  };
  switch (provider) {
    case "anthropic":
      checkAuthentication = new URL(base).hostname !== "api.anthropic.com";
      headers = { "x-api-key": apiKey, "anthropic-version": "2023-06-01" };
      break;
    case "google_generative_ai":
      checkAuthentication =
        new URL(base).hostname !== "generativelanguage.googleapis.com";
      headers = { "x-goog-api-key": apiKey };
      break;
    case "azure_openai":
      url = `${base.replace(/\/openai(?:\/v1)?$/, "")}/openai/models?api-version=2024-10-21`;
      headers = { "api-key": apiKey };
      break;
    case "azure_ai":
      headers = { "api-key": apiKey };
      break;
    case "azure_speech":
      url = `${origin}/sts/v1.0/issueToken`;
      method = "POST";
      headers = { "Ocp-Apim-Subscription-Key": apiKey };
      plainText = true;
      accept = (value) =>
        typeof value === "string" && value.split(".").length === 3;
      break;
    case "google_cloud":
      url = `${base}/operations?pageSize=1`;
      checkAuthentication = new URL(base).hostname !== "speech.googleapis.com";
      accept = (value) =>
        value !== null &&
        typeof value === "object" &&
        !Array.isArray(value) &&
        !record(value).error &&
        (record(value).operations === undefined ||
          Array.isArray(record(value).operations));
      break;
    case "google_vertex_ai":
      url = `${origin}/v1beta1/publishers/google/models?pageSize=1`;
      accept = (value) => Array.isArray(record(value).publisherModels);
      checkAuthentication = true;
      break;
    case "corti": {
      // Trading the client id and secret for a token is Corti's key check.
      const api = new URL(base);
      const region = /^api\.(eu|us)\.corti\.app$/.exec(api.hostname)?.[1];
      if (!region) throw new ProviderCredentialError("invalid_base_url");
      const [id, ...secret] = apiKey.split(":");
      if (!id || !secret.join(":"))
        throw new ProviderCredentialError("invalid_api_key");
      const tenant = api.pathname.replace(/\//g, "") || "base";
      url = `https://auth.${region}.corti.app/realms/${tenant}/protocol/openid-connect/token`;
      method = "POST";
      headers = { "Content-Type": "application/x-www-form-urlencoded" };
      body = new URLSearchParams({
        grant_type: "client_credentials",
        client_id: id.trim(),
        client_secret: secret.join(":").trim(),
        scope: "openid",
      }).toString();
      accept = (value) => typeof record(value).access_token === "string";
      break;
    }
    case "venice":
      // Venice's model catalog is public, even with an invalid bearer key.
      url = `${base}/api_keys/rate_limits`;
      accept = (value) => record(record(value).data).accessPermitted === true;
      checkAuthentication = new URL(base).hostname !== "api.venice.ai";
      break;
    case "openrouter":
      url = `${base}/key`;
      accept = (value) => typeof record(record(value).data).label === "string";
      break;
    case "deepgram":
      url = `${base}/projects`;
      headers = { Authorization: `Token ${apiKey}` };
      accept = (value) => Array.isArray(record(value).projects);
      break;
    case "assemblyai":
      url = `${base}/v2/transcript?limit=1`;
      headers = { Authorization: apiKey };
      accept = (value) => Array.isArray(record(value).transcripts);
      break;
    case "siliconflow":
      url = `${base}/user/info`;
      accept = (value) => record(value).status === true;
      break;
    case "xai":
      url = `${base}/api-key`;
      accept = (value) =>
        record(value).api_key_blocked === false &&
        record(value).api_key_disabled === false;
      break;
    case "cloudflare_workers_ai":
      url = `${origin}/client/v4/user/tokens/verify`;
      accept = (value) =>
        record(value).success === true &&
        record(record(value).result).status === "active";
      break;
    case "cartesia":
      url = `${base}/voices?limit=1`;
      headers["Cartesia-Version"] = "2025-04-16";
      checkAuthentication = true;
      accept = (value) =>
        Array.isArray(value) || Array.isArray(record(value).data);
      break;
    case "nari":
      url = `${origin}/v1/voices?model=qwen3-tts`;
      checkAuthentication = true;
      accept = (value) =>
        record(value).object === "list" && Array.isArray(record(value).data);
      break;
    case "wisprflow":
      url = `${origin}/api/v1/dash/warmup_dash`;
      checkAuthentication = true;
      accept = (value) => record(value).status === "warmed";
      break;
    case "speechify":
      // A key limited to dictation can't list voices; the 403 it gets already
      // tells it from a wrong key, which gets a 401.
      url = `${origin}/v1/voices`;
      forbiddenProvesKey = true;
      accept = (value) => Array.isArray(record(value).voices);
      break;
    case "smallestai":
      url = `${base}/waves/v1/voice-cloning`;
      checkAuthentication = true;
      accept = (value) => Array.isArray(record(value).data);
      break;
    case "fireworks":
      url = `${origin}/inference/v1/models`;
      checkAuthentication = true;
      break;
    case "deepseek":
      url = `${base}/user/balance`;
      accept = (value) => typeof record(value).is_available === "boolean";
      break;
    case "cohere":
      url = `${origin}/v1/check-api-key`;
      method = "POST";
      headers["Content-Type"] = "application/json";
      body = "{}";
      accept = (value) => record(value).valid === true;
      break;
    case "soniox":
      url = `${base}/v1/transcriptions?limit=1`;
      accept = (value) => Array.isArray(record(value).transcriptions);
      break;
    case "speechmatics":
      url = `${base}/jobs`;
      accept = (value) => Array.isArray(record(value).jobs);
      break;
    case "revai":
      url = `${base}/account`;
      accept = (value) => typeof record(value).id === "string";
      break;
    case "elevenlabs":
      url = `${base}/v1/user`;
      headers = { "xi-api-key": apiKey };
      accept = (value) => typeof record(value).user_id === "string";
      break;
    case "gladia":
      url = `${base}/v2/live?limit=1`;
      headers = { "x-gladia-key": apiKey };
      accept = (value) => Array.isArray(record(value).items);
      break;
    case "pyannote":
      url = `${base}/v1/test`;
      accept = (value) => record(value).status === "OK";
      break;
    case "dashscope":
      url = `${base}/compatible-mode/v1/models`;
      checkAuthentication = true;
      break;
    case "openai":
      checkAuthentication = new URL(base).hostname !== "api.openai.com";
      break;
    case "groq":
      checkAuthentication = new URL(base).hostname !== "api.groq.com";
      break;
    case "mistral":
      checkAuthentication = new URL(base).hostname !== "api.mistral.ai";
      break;
    default:
      checkAuthentication = true;
  }
  return {
    url,
    init: { method, headers, body },
    accept,
    checkAuthentication,
    plainText,
    forbiddenProvesKey,
  };
}

function record(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object"
    ? (value as Record<string, unknown>)
    : {};
}

async function readResponse(
  response: Response,
  plainText: boolean,
): Promise<unknown> {
  const limit = 8 * 1024 * 1024;
  const reader = response.body?.getReader();
  if (!reader) throw new Error("Empty verification response");
  let text = "";
  let size = 0;
  const decoder = new TextDecoder();
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > limit) {
        await reader.cancel();
        throw new Error("Verification response too large");
      }
      text += decoder.decode(value, { stream: true });
    }
    text += decoder.decode();
    if (plainText) return text;
    try {
      return JSON.parse(text);
    } catch {
      // A web page rather than an API answer.
      throw new ProviderCredentialError("base_url_not_found");
    }
  } finally {
    reader.releaseLock();
  }
}
