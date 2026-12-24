import assert from "node:assert/strict";
import { test } from "node:test";

import {
  normalizeProviderBaseUrl,
  ProviderCredentialError,
  verifyProviderCredentials,
  providerCredentialIdentity,
} from "./index.ts";

const credential = {
  provider: "openai",
  baseUrl: "https://api.openai.com/v1",
  apiKey: "synthetic-key",
};

test("accepts an authenticated model response, without sending keys in URLs", async () => {
  const requests = [];
  await verifyProviderCredentials(credential, async (url, init) => {
    requests.push({ url, init });
    return Response.json({ data: [] });
  });
  assert.equal(requests[0].url, "https://api.openai.com/v1/models");
  assert.equal(requests[0].init.headers.Authorization, "Bearer synthetic-key");
  assert.equal(requests[0].init.redirect, "error");
  assert.equal(requests.length, 1);
  assert.ok(
    !providerCredentialIdentity(credential).includes(credential.apiKey),
  );
  assert.notEqual(
    providerCredentialIdentity(credential),
    providerCredentialIdentity({ ...credential, apiKey: "other" }),
  );
});

for (const [status, message] of [
  [401, /rejected/],
  [403, /permissions/],
  [429, /rate limiting/],
  [500, /couldn’t check this key right now/],
  [404, /Nothing answered at this base URL/],
]) {
  test(`does not save on HTTP ${status}, or expose response secrets`, async () => {
    await assert.rejects(
      verifyProviderCredentials(
        credential,
        async () => new Response("secret-key-echo", { status }),
      ),
      (error) => {
        assert.match(error.message, message);
        assert.ok(!error.message.includes("secret-key-echo"));
        assert.ok(error instanceof ProviderCredentialError);
        assert.equal(error.retryable, ![401, 403, 404].includes(status));
        return true;
      },
    );
  });
}

for (const body of [
  { error: "invalid key", data: [] },
  { valid: false },
  "<html>success</html>",
  null,
]) {
  test(`does not treat an arbitrary 200 response as verification: ${JSON.stringify(body)}`, async () => {
    await assert.rejects(
      verifyProviderCredentials(credential, async () => Response.json(body)),
    );
  });
}

test("a public model catalog cannot validate a key", async () => {
  await assert.rejects(
    verifyProviderCredentials({ ...credential, provider: "custom" }, async () =>
      Response.json({ data: [] }),
    ),
    /doesn’t support API key verification/,
  );
});

test("custom STT validates configuration without probing an OpenAI model catalog", async () => {
  const fetcher = async () => {
    assert.fail("Custom STT must not send model-list or control-key requests");
  };
  for (const baseUrl of [
    "http://127.0.0.1:8000/v1",
    "https://stt.example/v1",
  ]) {
    await verifyProviderCredentials(
      { ...credential, type: "stt", provider: "custom", baseUrl },
      fetcher,
    );
  }
});

test("custom STT still rejects unsafe URLs and malformed keys before saving", async () => {
  for (const update of [
    { baseUrl: "not-a-url" },
    { baseUrl: "http://stt.example/v1" },
    { baseUrl: "https://user:password@stt.example/v1" },
    { baseUrl: "https://stt.example/v1?key=secret" },
    { apiKey: "" },
    { apiKey: "bad\nkey" },
  ]) {
    await assert.rejects(
      verifyProviderCredentials(
        { ...credential, type: "stt", provider: "custom", ...update },
        async () => assert.fail("Invalid configuration must not send requests"),
      ),
      ProviderCredentialError,
    );
  }
});

test("Custom LLM still requires key proof after accepting the same STT configuration", async () => {
  const custom = { ...credential, provider: "custom" };
  let calls = 0;
  const fetcher = async () => {
    calls++;
    return Response.json({ data: [] });
  };
  await verifyProviderCredentials({ ...custom, type: "stt" }, fetcher);
  assert.equal(calls, 0);
  await assert.rejects(
    verifyProviderCredentials({ ...custom, type: "llm" }, fetcher),
    /doesn’t support API key verification/,
  );
  assert.equal(calls, 2);
});

test("a gateway must accept the candidate key and reject the control key", async () => {
  const keys = [];
  await verifyProviderCredentials(
    { ...credential, provider: "custom" },
    async (_url, init) => {
      keys.push(init.headers.Authorization);
      return keys.length === 1
        ? Response.json({ data: [] })
        : new Response(null, { status: 401 });
    },
  );
  assert.deepEqual(keys, [
    "Bearer synthetic-key",
    "Bearer librelog-invalid-key-verification",
  ]);
});

for (const status of [429, 500]) {
  test(`an inconclusive control response (${status}) is retryable and never cached as proof`, async () => {
    let calls = 0;
    let controlStatus = status;
    const fetcher = async (_url, init) => {
      calls++;
      return init.headers.Authorization === "Bearer synthetic-key"
        ? Response.json({ data: [] })
        : new Response(null, { status: controlStatus });
    };
    const custom = { ...credential, provider: "custom" };
    await assert.rejects(
      verifyProviderCredentials(custom, fetcher),
      (error) => {
        assert.ok(error instanceof ProviderCredentialError);
        assert.equal(error.retryable, true);
        assert.doesNotMatch(error.message, /doesn’t support/);
        return true;
      },
    );
    controlStatus = 401;
    await verifyProviderCredentials(custom, fetcher);
    assert.equal(calls, 4);
  });
}

test("Vertex verifies tokens through the beta publisher catalog, separate from the project inference path", async () => {
  const requests = [];
  await verifyProviderCredentials(
    {
      ...credential,
      provider: "google_vertex_ai",
      baseUrl:
        "https://us-central1-aiplatform.googleapis.com/v1/projects/test-project/locations/us-central1/endpoints/openapi",
    },
    async (url, init) => {
      requests.push({ url, authorization: init.headers.Authorization });
      return requests.length === 1
        ? Response.json({
            publisherModels: [{ name: "publishers/google/models/test" }],
          })
        : new Response(null, { status: 401 });
    },
  );
  assert.deepEqual(requests, [
    {
      url: "https://us-central1-aiplatform.googleapis.com/v1beta1/publishers/google/models?pageSize=1",
      authorization: "Bearer synthetic-key",
    },
    {
      url: "https://us-central1-aiplatform.googleapis.com/v1beta1/publishers/google/models?pageSize=1",
      authorization: "Bearer librelog-invalid-key-verification",
    },
  ]);
});

for (const [provider, path, header, value, payload] of [
  [
    "openrouter",
    "/v1/key",
    "Authorization",
    "Bearer synthetic-key",
    { data: { label: "test key" } },
  ],
  [
    "deepgram",
    "/v1/projects",
    "Authorization",
    "Token synthetic-key",
    { projects: [] },
  ],
  [
    "assemblyai",
    "/v1/v2/transcript?limit=1",
    "Authorization",
    "synthetic-key",
    { transcripts: [] },
  ],
  ["anthropic", "/v1/models", "x-api-key", "synthetic-key", { data: [] }],
  [
    "google_generative_ai",
    "/v1/models",
    "x-goog-api-key",
    "synthetic-key",
    { models: [] },
  ],
  [
    "siliconflow",
    "/v1/user/info",
    "Authorization",
    "Bearer synthetic-key",
    { status: true },
  ],
  [
    "cohere",
    "/v1/check-api-key",
    "Authorization",
    "Bearer synthetic-key",
    { valid: true },
  ],
  [
    "gladia",
    "/v1/v2/live?limit=1",
    "x-gladia-key",
    "synthetic-key",
    { items: [] },
  ],
  [
    "elevenlabs",
    "/v1/v1/user",
    "xi-api-key",
    "synthetic-key",
    { user_id: "test" },
  ],
  [
    "azure_openai",
    "/v1/openai/models?api-version=2024-10-21",
    "api-key",
    "synthetic-key",
    { data: [] },
  ],
]) {
  test(`uses ${provider}'s authentication protocol`, async () => {
    const host =
      provider === "anthropic"
        ? "api.anthropic.com"
        : provider === "google_generative_ai"
          ? "generativelanguage.googleapis.com"
          : "api.openai.com";
    await verifyProviderCredentials(
      { ...credential, provider, baseUrl: `https://${host}/v1` },
      async (url, init) => {
        assert.equal(url, `https://${host}${path}`);
        assert.equal(init.headers[header], value);
        return Response.json(payload);
      },
    );
  });
}

test("a negative Cohere validity result is rejected despite HTTP 200", async () => {
  await assert.rejects(
    verifyProviderCredentials({ ...credential, provider: "cohere" }, async () =>
      Response.json({ valid: false }),
    ),
    /did not confirm/,
  );
});

test("cancellation does not validate a key", async () => {
  const controller = new AbortController();
  await assert.rejects(
    verifyProviderCredentials(
      credential,
      async () => {
        controller.abort();
        return Response.json({ data: [] });
      },
      controller.signal,
    ),
    /Couldn’t verify/,
  );
});

test("network failures are not mislabeled as invalid credentials", async () => {
  await assert.rejects(
    verifyProviderCredentials(credential, async () => {
      throw Error("secret-key");
    }),
    /Couldn’t verify this key. Check your connection/,
  );
});

test("rejects malformed credentials and unsafe endpoints before a request", async () => {
  for (const update of [
    { apiKey: "" },
    { apiKey: "a\nb" },
    { baseUrl: "not-a-url" },
    { baseUrl: "http://remote.test" },
    { baseUrl: "https://u:p@remote.test" },
    { baseUrl: "https://remote.test/?token=test" },
  ]) {
    await assert.rejects(
      verifyProviderCredentials({ ...credential, ...update }, () =>
        assert.fail("Unexpected network request"),
      ),
      (error) => {
        assert.ok(error instanceof ProviderCredentialError);
        assert.equal(error.retryable, false);
        return true;
      },
    );
  }
});

test("public catalogs at overridden OpenAI endpoints are not trusted", async () => {
  await assert.rejects(
    verifyProviderCredentials(
      { ...credential, baseUrl: "https://public.example/v1" },
      async () => Response.json({ data: [] }),
    ),
    /doesn’t support API key verification/,
  );
});

test("reuses recent proof only for the same credential and endpoint", async () => {
  let requests = 0;
  const fetcher = async () => {
    requests++;
    return Response.json({ data: [] });
  };
  await verifyProviderCredentials(credential, fetcher);
  await verifyProviderCredentials(credential, fetcher);
  assert.equal(requests, 1);
  await verifyProviderCredentials(
    { ...credential, apiKey: "replacement" },
    fetcher,
  );
  assert.equal(requests, 2);
  await verifyProviderCredentials(
    { ...credential, baseUrl: credential.baseUrl + "/new" },
    fetcher,
  );
  assert.equal(requests, 3);
});

test("never caches a failed verification as accepted", async () => {
  let rejected = true;
  let calls = 0;
  const fetcher = async () => {
    calls++;
    return rejected
      ? new Response(null, { status: 401 })
      : Response.json({ data: [] });
  };
  await assert.rejects(
    verifyProviderCredentials(credential, fetcher),
    /rejected/,
  );
  rejected = false;
  await verifyProviderCredentials(credential, fetcher);
  assert.equal(calls, 2);
});

test("Nari verifies keys using its non-billable authenticated voice catalog", async () => {
  const requests = [];
  await verifyProviderCredentials(
    {
      type: "stt",
      provider: "nari",
      baseUrl: "https://api.narilabs.com",
      apiKey: "synthetic-key",
    },
    async (url, init) => {
      requests.push({ url, init });
      return requests.length === 1
        ? Response.json({ object: "list", model: "qwen3-tts", data: [] })
        : new Response(null, { status: 401 });
    },
  );
  assert.equal(requests.length, 2);
  assert.equal(
    requests[0].url,
    "https://api.narilabs.com/v1/voices?model=qwen3-tts",
  );
  assert.equal(requests[0].init.headers.Authorization, "Bearer synthetic-key");
  assert.equal(
    requests[1].init.headers.Authorization,
    "Bearer librelog-invalid-key-verification",
  );
});

test("validates Wispr Flow with its authenticated warmup endpoint", async () => {
  const requests = [];
  await verifyProviderCredentials(
    {
      provider: "wisprflow",
      baseUrl: "https://platform-api.wisprflow.ai",
      apiKey: "synthetic-key",
    },
    async (url, init) => {
      requests.push({ url, init });
      assert.equal(
        url,
        "https://platform-api.wisprflow.ai/api/v1/dash/warmup_dash",
      );
      if (init.headers.Authorization !== "Bearer synthetic-key")
        return new Response(null, { status: 401 });
      return Response.json({ status: "warmed" });
    },
  );
  assert.equal(requests.length, 2);
  assert.equal(requests[0].init.headers.Authorization, "Bearer synthetic-key");
  assert.equal(
    requests[1].init.headers.Authorization,
    "Bearer librelog-invalid-key-verification",
  );
});

test("Venice verifies account access instead of its public model catalog", async () => {
  const requests = [];
  await verifyProviderCredentials(
    {
      ...credential,
      provider: "venice",
      baseUrl: "https://api.venice.ai/api/v1",
    },
    async (url, init) => {
      requests.push({ url, init });
      return Response.json({ data: { accessPermitted: true } });
    },
  );
  assert.equal(requests.length, 1);
  assert.equal(
    requests[0].url,
    "https://api.venice.ai/api/v1/api_keys/rate_limits",
  );
  assert.equal(requests[0].init.headers.Authorization, "Bearer synthetic-key");
});

for (const data of [{ accessPermitted: false }, [], {}]) {
  test(`Venice rejects unconfirmed access: ${JSON.stringify(data)}`, async () => {
    await assert.rejects(
      verifyProviderCredentials(
        {
          ...credential,
          provider: "venice",
          baseUrl: "https://api.venice.ai/api/v1",
        },
        async () => Response.json({ data }),
      ),
      ProviderCredentialError,
    );
  });
}

test("native streaming providers validate input without requiring a model catalog", async () => {
  const fetcher = async () => {
    throw new Error("No documented credential probe");
  };
  for (const provider of [
    "inworld",
    "gradium",
    "amazon_bedrock",
    "modulate",
    "alebex",
    "nvidia",
  ]) {
    await verifyProviderCredentials(
      { ...credential, type: "stt", provider },
      fetcher,
    );
  }
  await verifyProviderCredentials(
    {
      ...credential,
      type: "stt",
      provider: "nvidia",
      baseUrl: "http://localhost:9000",
      apiKey: "",
    },
    fetcher,
  );
  await assert.rejects(
    verifyProviderCredentials(
      { ...credential, type: "stt", provider: "inworld", apiKey: "" },
      fetcher,
    ),
    /valid API key/,
  );
});

test("an Anthropic key verifies when the base URL was pasted as the messages endpoint", async () => {
  const requests = [];
  await verifyProviderCredentials(
    {
      type: "llm",
      provider: "anthropic",
      baseUrl: "https://api.anthropic.com/v1/messages",
      apiKey: "anthropic-synthetic-key",
    },
    async (url, init) => {
      requests.push({ url, init });
      return Response.json({ data: [{ id: "claude-test" }] });
    },
  );
  assert.deepEqual(
    requests.map(({ url }) => url),
    ["https://api.anthropic.com/v1/models"],
  );
  assert.equal(
    requests[0].init.headers["x-api-key"],
    "anthropic-synthetic-key",
  );
  assert.equal(requests[0].init.headers["anthropic-version"], "2023-06-01");
});

test("a missing endpoint reports a wrong base URL, not a connection problem", async () => {
  for (const respond of [
    () => new Response("not found", { status: 404 }),
    () => new Response("<!doctype html><title>Console</title>"),
  ]) {
    await assert.rejects(
      verifyProviderCredentials(
        { ...credential, baseUrl: "https://example.com/somewhere" },
        async () => respond(),
      ),
      (error) => {
        assert.ok(error instanceof ProviderCredentialError);
        assert.equal(error.code, "base_url_not_found");
        assert.equal(error.retryable, false);
        return true;
      },
    );
  }
});

for (const [type, provider, input, expected] of [
  [
    "llm",
    "anthropic",
    "https://api.anthropic.com/v1/messages",
    "https://api.anthropic.com/v1",
  ],
  [
    "llm",
    "anthropic",
    " https://api.anthropic.com/v1/messages/ ",
    "https://api.anthropic.com/v1",
  ],
  [
    "llm",
    "anthropic",
    "https://api.anthropic.com",
    "https://api.anthropic.com/v1",
  ],
  [
    "llm",
    "anthropic",
    "api.anthropic.com/v1/models",
    "https://api.anthropic.com/v1",
  ],
  [
    "llm",
    "anthropic",
    "https://gateway.example/anthropic/v1/messages",
    "https://gateway.example/anthropic/v1",
  ],
  [
    "llm",
    "openai",
    "https://api.openai.com/v1/chat/completions",
    "https://api.openai.com/v1",
  ],
  [
    "llm",
    "openai",
    "https://api.openai.com/v1/responses",
    "https://api.openai.com/v1",
  ],
  [
    "llm",
    "openrouter",
    "https://openrouter.ai/api/v1/chat/completions",
    "https://openrouter.ai/api/v1",
  ],
  [
    "llm",
    "openrouter",
    "https://openrouter.ai",
    "https://openrouter.ai/api/v1",
  ],
  [
    "llm",
    "groq",
    "https://api.groq.com/openai/v1/models",
    "https://api.groq.com/openai/v1",
  ],
  [
    "llm",
    "ollama",
    "http://127.0.0.1:11434/v1/chat/completions",
    "http://127.0.0.1:11434/v1",
  ],
  [
    "llm",
    "custom",
    "https://llm.example/v1/completions",
    "https://llm.example/v1",
  ],
  [
    "llm",
    "custom",
    "https://llm.example/v1/embeddings///",
    "https://llm.example/v1",
  ],
  [
    "llm",
    "alibaba_cloud",
    "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
  ],
  [
    "llm",
    "fireworks",
    "https://api.fireworks.ai/inference/v1",
    "https://api.fireworks.ai/inference/v1",
  ],
  [
    "llm",
    "google_generative_ai",
    "https://generativelanguage.googleapis.com/v1beta/models",
    "https://generativelanguage.googleapis.com/v1beta",
  ],
  [
    "llm",
    "google_generative_ai",
    "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key=secret",
    "https://generativelanguage.googleapis.com/v1beta",
  ],
  [
    "llm",
    "google_generative_ai",
    "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
    "https://generativelanguage.googleapis.com/v1beta",
  ],
  [
    "llm",
    "azure_openai",
    "https://res.openai.azure.com/openai/deployments/gpt/chat/completions?api-version=2024-10-21",
    "https://res.openai.azure.com/openai",
  ],
  [
    "llm",
    "azure_openai",
    "https://res.openai.azure.com/openai/v1",
    "https://res.openai.azure.com/openai",
  ],
  ["llm", "claude", "https://api.anthropic.com", "https://api.anthropic.com"],
  [
    "llm",
    "chatgpt",
    "https://chatgpt.com/backend-api/codex",
    "https://chatgpt.com/backend-api/codex",
  ],
  [
    "llm",
    "openai",
    "https://proxy.example/v1?team=1",
    "https://proxy.example/v1?team=1",
  ],
  [
    "stt",
    "openai",
    "https://api.openai.com/v1/audio/transcriptions",
    "https://api.openai.com/v1",
  ],
  [
    "stt",
    "groq",
    "https://api.groq.com/openai/v1/audio/translations",
    "https://api.groq.com/openai/v1",
  ],
  [
    "stt",
    "deepgram",
    "https://api.deepgram.com/v1/listen",
    "https://api.deepgram.com/v1",
  ],
  [
    "stt",
    "revai",
    "https://api.rev.ai/speechtotext/v1",
    "https://api.rev.ai/speechtotext/v1",
  ],
  [
    "stt",
    "speechmatics",
    "https://eu1.asr.api.speechmatics.com/v2/",
    "https://eu1.asr.api.speechmatics.com/v2",
  ],
  [
    "stt",
    "custom",
    "https://stt.example/v1/models",
    "https://stt.example/v1/models",
  ],
  ["stt", "soniqo", "soniqo://local", "soniqo://local"],
  ["llm", "openai", "", ""],
  ["llm", "openai", "not a url", "not a url"],
]) {
  test(`normalizes ${type} ${provider} base URL ${JSON.stringify(input)}`, () => {
    assert.equal(normalizeProviderBaseUrl(type, provider, input), expected);
  });
}

test("Corti's client secret is checked for a token, and only at Corti", async () => {
  const corti = {
    type: "stt",
    provider: "corti",
    baseUrl: "https://api.us.corti.app/acme",
    apiKey: "client:secret",
  };
  const requests = [];
  await verifyProviderCredentials(corti, async (url, init) => {
    requests.push({ url, body: init.body });
    return Response.json({ access_token: "token" });
  });
  assert.deepEqual(requests, [
    {
      url: "https://auth.us.corti.app/realms/acme/protocol/openid-connect/token",
      body: "grant_type=client_credentials&client_id=client&client_secret=secret&scope=openid",
    },
  ]);
  for (const wrong of [
    { apiKey: "no-colon" },
    { baseUrl: "https://corti.example.com" },
  ])
    await assert.rejects(
      verifyProviderCredentials({ ...corti, ...wrong }, async () => {
        assert.fail("nothing is sent");
      }),
    );
});

test("a Speechify key limited to dictation is still a valid key", async () => {
  const speechify = {
    type: "stt",
    provider: "speechify",
    baseUrl: "https://api.speechify.ai",
    apiKey: "key",
  };
  const answer = (status) => async (url) => {
    assert.equal(url, "https://api.speechify.ai/v1/voices");
    return Response.json({}, { status });
  };
  await verifyProviderCredentials(speechify, answer(403));
  await assert.rejects(
    verifyProviderCredentials({ ...speechify, apiKey: "wrong" }, answer(401)),
    { code: "key_rejected" },
  );
});
