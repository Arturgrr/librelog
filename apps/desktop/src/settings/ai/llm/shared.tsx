import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import {
  AlibabaCloud,
  Anthropic,
  Apple,
  Bedrock,
  Azure,
  AzureAI,
  Cerebras,
  Claude,
  WorkersAI,
  Cohere,
  DeepSeek,
  Fireworks,
  Gemini,
  GithubCopilot,
  Grok,
  VertexAI,
  Groq,
  LmStudio,
  Mistral,
  Moonshot,
  Ollama,
  OpenAI,
  OpenRouter,
  SiliconCloud,
  Together,
  XAI,
  ZAI,
} from "@lobehub/icons";
import type { ReactNode } from "react";

import { Cpu, Plugs, Shuffle } from "@anlg/ui/components/icons";

import { ProviderBrandImage, ProviderLobeIcon } from "~/settings/ai/shared";
import { type ProviderRequirement } from "~/settings/ai/shared/eligibility";
import { checkAntigravityAvailability } from "~/settings/ai/shared/list-antigravity";
import { checkAppleFoundationModelAvailability } from "~/settings/ai/shared/list-apple-foundation";
import { checkBuiltinAvailability } from "~/settings/ai/shared/list-builtin";
import {
  checkLMStudioAvailability,
  checkOllamaAvailability,
  checkUnslothAvailability,
} from "~/settings/ai/shared/local-provider-availability";
import { SUBSCRIPTION_BADGE } from "~/settings/ai/shared/provider-labels";
import { sortProviders } from "~/settings/ai/shared/sort-providers";
import { docsUrl } from "~/shared/links";

export type Provider = {
  id: string;
  displayName: string;
  badge: MessageDescriptor | null;
  icon: ReactNode;
  baseUrl?: string;
  authKind?: "api" | "subscription";
  requirements: ProviderRequirement[];
  checkAvailability?: (baseUrl: string, apiKey: string) => Promise<boolean>;
  hideAdvanced?: boolean;
  links?: {
    download?: { label: MessageDescriptor; url: string };
    models?: { label: MessageDescriptor; url: string };
    setup?: { label: MessageDescriptor; url: string };
  };
};

const _PROVIDERS = [
  {
    id: "claude",
    displayName: "Claude",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={Claude} />,
    baseUrl: "https://api.anthropic.com/v1",
    authKind: "subscription",
    hideAdvanced: true,
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      setup: {
        label: msg`Claude Pro / Max`,
        url: "https://claude.ai/upgrade",
      },
    },
  },
  {
    id: "chatgpt",
    displayName: "ChatGPT",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={OpenAI} />,
    baseUrl: "https://chatgpt.com/backend-api/codex",
    authKind: "subscription",
    hideAdvanced: true,
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      setup: {
        label: msg`ChatGPT plans`,
        url: "https://chatgpt.com/",
      },
    },
  },
  {
    id: "grok",
    displayName: "Grok",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={Grok} />,
    baseUrl: "https://api.x.ai/v1",
    authKind: "subscription",
    hideAdvanced: true,
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      setup: {
        label: msg`SuperGrok`,
        url: "https://grok.com/",
      },
    },
  },
  {
    id: "github_copilot",
    displayName: "GitHub Copilot",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={GithubCopilot} />,
    baseUrl: "https://api.githubcopilot.com",
    authKind: "subscription",
    hideAdvanced: true,
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      setup: {
        label: msg`GitHub Copilot`,
        url: "https://github.com/features/copilot",
      },
    },
  },
  {
    id: "kimi_code",
    displayName: "Kimi Code",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={Moonshot} />,
    baseUrl: "https://api.kimi.com/coding/v1",
    authKind: "subscription",
    hideAdvanced: true,
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      setup: {
        label: msg`Kimi Code membership`,
        url: "https://www.kimi.com/en/help/kimi-code/membership-guide",
      },
    },
  },
  {
    id: "antigravity",
    displayName: "Google AI (Antigravity)",
    badge: SUBSCRIPTION_BADGE,
    icon: <ProviderLobeIcon icon={Gemini} />,
    baseUrl: undefined,
    authKind: "subscription",
    requirements: [],
    checkAvailability: checkAntigravityAvailability,
    hideAdvanced: true,
  },
  {
    id: "builtin",
    displayName: "Built-in models",
    badge: null,
    icon: <Cpu />,
    baseUrl: undefined,
    requirements: [],
    checkAvailability: checkBuiltinAvailability,
    hideAdvanced: true,
  },
  {
    id: "apple_foundation",
    displayName: "Apple Intelligence",
    badge: null,
    icon: <ProviderLobeIcon icon={Apple} />,
    baseUrl: undefined,
    requirements: [],
    checkAvailability: checkAppleFoundationModelAvailability,
    hideAdvanced: true,
  },
  {
    id: "lmstudio",
    displayName: "LM Studio",
    badge: null,
    icon: <ProviderLobeIcon icon={LmStudio} />,
    baseUrl: "http://127.0.0.1:1234/v1",
    requirements: [],
    checkAvailability: checkLMStudioAvailability,
    links: {
      download: {
        label: msg`Download LM Studio`,
        url: "https://lmstudio.ai/download",
      },
      models: {
        label: msg`Available models`,
        url: "https://lmstudio.ai/models",
      },
      setup: {
        label: msg`Setup guide`,
        url: docsUrl("ai-setup", "lm-studio"),
      },
    },
  },
  {
    id: "ollama",
    displayName: "Ollama",
    badge: null,
    icon: <ProviderLobeIcon icon={Ollama} />,
    baseUrl: "http://127.0.0.1:11434/v1",
    requirements: [],
    checkAvailability: checkOllamaAvailability,
    links: {
      download: {
        label: msg`Download Ollama`,
        url: "https://ollama.com/download",
      },
      models: {
        label: msg`Available models`,
        url: "https://ollama.com/library",
      },
      setup: {
        label: msg`Setup guide`,
        url: docsUrl("ai-setup", "ollama"),
      },
    },
  },
  {
    id: "unsloth",
    displayName: "Unsloth",
    badge: null,
    icon: (
      <ProviderBrandImage
        src="/assets/unsloth-mark.png"
        alt="Unsloth"
        preserveColor
      />
    ),
    baseUrl: "http://127.0.0.1:8888/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    checkAvailability: checkUnslothAvailability,
    links: {
      download: {
        label: msg`Download Unsloth`,
        url: "https://unsloth.ai/docs/desktop",
      },
      models: {
        label: msg`Available models`,
        url: "https://huggingface.co/unsloth",
      },
      setup: {
        label: msg`Setup guide`,
        url: docsUrl("ai-setup", "unsloth"),
      },
    },
  },
  {
    id: "venice",
    displayName: "Venice",
    badge: null,
    icon: (
      <ProviderBrandImage src="/assets/venice.png" alt="Venice" preserveColor />
    ),
    baseUrl: "https://api.venice.ai/api/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.venice.ai/models/text",
      },
      setup: {
        label: msg`API setup`,
        url: "https://venice.ai/settings/api",
      },
    },
  },
  {
    id: "openrouter",
    displayName: "OpenRouter",
    badge: null,
    icon: <ProviderLobeIcon icon={OpenRouter} />,
    baseUrl: "https://openrouter.ai/api/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://openrouter.ai/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://openrouter.ai/settings/keys",
      },
    },
  },
  {
    id: "openai",
    displayName: "OpenAI",
    badge: null,
    icon: <ProviderLobeIcon icon={OpenAI} />,
    baseUrl: "https://api.openai.com/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://platform.openai.com/docs/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://platform.openai.com/api-keys",
      },
    },
  },
  {
    id: "moonshot",
    displayName: "Moonshot AI",
    badge: null,
    icon: <ProviderLobeIcon icon={Moonshot} />,
    baseUrl: "https://api.moonshot.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://platform.kimi.ai/docs/api/list-models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://platform.kimi.ai/docs/overview",
      },
    },
  },
  {
    id: "zai",
    displayName: "Z.AI",
    badge: null,
    icon: <ProviderLobeIcon icon={ZAI} />,
    baseUrl: "https://api.z.ai/api/paas/v4",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.z.ai/guides/overview/overview",
      },
      setup: {
        label: msg`API setup`,
        url: "https://docs.z.ai/api-reference/introduction",
      },
    },
  },
  {
    id: "deepseek",
    displayName: "DeepSeek",
    badge: null,
    icon: <ProviderLobeIcon icon={DeepSeek} />,
    baseUrl: "https://api.deepseek.com",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://api-docs.deepseek.com/quick_start/pricing",
      },
      setup: {
        label: msg`API setup`,
        url: "https://platform.deepseek.com/api_keys",
      },
    },
  },
  {
    id: "alibaba_cloud",
    displayName: "Alibaba Cloud Model Studio",
    badge: null,
    icon: <ProviderLobeIcon icon={AlibabaCloud} />,
    baseUrl: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://www.alibabacloud.com/help/en/model-studio/getting-started/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://www.alibabacloud.com/help/en/model-studio/base-url",
      },
    },
  },
  {
    id: "siliconflow",
    displayName: "SiliconFlow",
    badge: null,
    icon: <ProviderLobeIcon icon={SiliconCloud} />,
    baseUrl: "https://api.siliconflow.com/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.siliconflow.com/en/userguide/introduction",
      },
      setup: {
        label: msg`API setup`,
        url: "https://docs.siliconflow.com/en/userguide/quickstart",
      },
    },
  },
  {
    id: "cohere",
    displayName: "Cohere",
    badge: null,
    icon: <ProviderLobeIcon icon={Cohere} />,
    baseUrl: "https://api.cohere.ai/compatibility/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.cohere.com/docs/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://docs.cohere.com/docs/compatibility-api",
      },
    },
  },
  {
    id: "groq",
    displayName: "Groq",
    badge: null,
    icon: <ProviderLobeIcon icon={Groq} />,
    baseUrl: "https://api.groq.com/openai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://console.groq.com/docs/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://console.groq.com/keys",
      },
    },
  },
  {
    id: "xai",
    displayName: "xAI",
    badge: null,
    icon: <ProviderLobeIcon icon={XAI} />,
    baseUrl: "https://api.x.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.x.ai/developers/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://console.x.ai/",
      },
    },
  },
  {
    id: "together",
    displayName: "Together AI",
    badge: null,
    icon: <ProviderLobeIcon icon={Together} />,
    baseUrl: "https://api.together.xyz/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.together.ai/docs/serverless-models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://api.together.ai/settings/api-keys",
      },
    },
  },
  {
    id: "fireworks",
    displayName: "Fireworks AI",
    badge: null,
    icon: <ProviderLobeIcon icon={Fireworks} />,
    baseUrl: "https://api.fireworks.ai/inference/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://fireworks.ai/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://fireworks.ai/account/api-keys",
      },
    },
  },
  {
    id: "cerebras",
    displayName: "Cerebras",
    badge: null,
    icon: <ProviderLobeIcon icon={Cerebras} />,
    baseUrl: "https://api.cerebras.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://inference-docs.cerebras.ai/models/overview",
      },
      setup: {
        label: msg`API setup`,
        url: "https://cloud.cerebras.ai/",
      },
    },
  },
  {
    id: "scaleway",
    displayName: "Scaleway",
    badge: null,
    icon: <ProviderBrandImage src="/assets/scaleway-mark.svg" alt="Scaleway" />,
    baseUrl: "https://api.scaleway.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://www.scaleway.com/en/docs/generative-apis/reference-content/supported-models/",
      },
      setup: {
        label: msg`API setup`,
        url: "https://console.scaleway.com/iam/api-keys",
      },
    },
  },
  {
    id: "tinfoil",
    displayName: "Tinfoil",
    badge: null,
    icon: <Shuffle />,
    baseUrl: "https://inference.tinfoil.sh/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.tinfoil.sh/models/catalog",
      },
      setup: { label: msg`API setup`, url: "https://tinfoil.sh/dashboard" },
    },
  },
  {
    id: "amazon_bedrock",
    displayName: "Amazon Bedrock",
    badge: null,
    icon: <ProviderLobeIcon icon={Bedrock} />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html",
      },
      setup: {
        label: msg`API setup`,
        url: "https://docs.aws.amazon.com/bedrock/latest/userguide/bedrock-mantle.html",
      },
    },
  },
  {
    id: "google_vertex_ai",
    displayName: "Google Vertex AI",
    badge: null,
    icon: <ProviderLobeIcon icon={VertexAI} />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://cloud.google.com/vertex-ai/generative-ai/docs/learn/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://cloud.google.com/vertex-ai/generative-ai/docs/multimodal/call-vertex-using-openai-library",
      },
    },
  },
  {
    id: "cloudflare_workers_ai",
    displayName: "Cloudflare Workers AI",
    badge: null,
    icon: <ProviderLobeIcon icon={WorkersAI} />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://developers.cloudflare.com/workers-ai/models/",
      },
      setup: {
        label: msg`API setup`,
        url: "https://developers.cloudflare.com/workers-ai/configuration/open-ai-compatibility/",
      },
    },
  },
  {
    id: "anthropic",
    displayName: "Anthropic",
    badge: null,
    icon: <ProviderLobeIcon icon={Anthropic} />,
    baseUrl: "https://api.anthropic.com/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.anthropic.com/en/docs/about-claude/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://console.anthropic.com/settings/keys",
      },
    },
  },
  {
    id: "mistral",
    displayName: "Mistral",
    badge: null,
    icon: <ProviderLobeIcon icon={Mistral} />,
    baseUrl: "https://api.mistral.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://docs.mistral.ai/getting-started/models/",
      },
      setup: {
        label: msg`API setup`,
        url: "https://console.mistral.ai/api-keys",
      },
    },
  },
  {
    id: "meta",
    displayName: "Meta Muse",
    badge: null,
    icon: (
      <ProviderBrandImage
        src="/assets/model-icons/meta-logo.svg"
        alt="Meta Muse"
        preserveColor
        className="rounded-xs"
      />
    ),
    baseUrl: "https://api.meta.ai/v1",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://dev.meta.ai/docs/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://dev.meta.ai/",
      },
    },
  },
  {
    id: "azure_openai",
    displayName: "Azure OpenAI",
    badge: null,
    icon: <ProviderLobeIcon icon={Azure} />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://learn.microsoft.com/azure/ai-foundry/openai/concepts/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://learn.microsoft.com/azure/ai-foundry/openai/how-to/create-resource",
      },
    },
  },
  {
    id: "azure_ai",
    displayName: "Azure AI Foundry",
    badge: null,
    icon: <ProviderLobeIcon icon={AzureAI} />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://learn.microsoft.com/azure/ai-foundry/how-to/model-catalog-overview",
      },
      setup: {
        label: msg`API setup`,
        url: "https://ai.azure.com/",
      },
    },
  },
  {
    id: "google_generative_ai",
    displayName: "Google Gemini",
    badge: null,
    icon: <ProviderLobeIcon icon={Gemini} />,
    baseUrl: "https://generativelanguage.googleapis.com/v1beta",
    requirements: [{ kind: "requires_config", fields: ["api_key"] }],
    links: {
      models: {
        label: msg`Available models`,
        url: "https://ai.google.dev/gemini-api/docs/models",
      },
      setup: {
        label: msg`API setup`,
        url: "https://aistudio.google.com/api-keys",
      },
    },
  },
  {
    id: "litellm",
    displayName: "LiteLLM",
    badge: null,
    icon: <Plugs />,
    baseUrl: undefined,
    requirements: [{ kind: "requires_config", fields: ["base_url"] }],
    links: {
      setup: {
        label: msg`Proxy setup`,
        url: "https://docs.litellm.ai/docs/simple_proxy",
      },
    },
  },
  {
    id: "custom",
    displayName: "Custom",
    badge: null,
    icon: <Shuffle />,
    baseUrl: undefined,
    requirements: [
      { kind: "requires_config", fields: ["base_url", "api_key"] },
    ],
  },
] as const satisfies readonly Provider[];

const PROVIDER_ORDER = [
  "claude",
  "chatgpt",
  "grok",
  "github_copilot",
  "kimi_code",
  "openai",
  "anthropic",
  "google_generative_ai",
  "openrouter",
  "venice",
  "moonshot",
  "zai",
  "deepseek",
  "alibaba_cloud",
  "siliconflow",
  "amazon_bedrock",
  "azure_openai",
  "google_vertex_ai",
  "azure_ai",
  "groq",
  "builtin",
  "ollama",
  "xai",
  "mistral",
  "meta",
  "together",
  "cohere",
  "fireworks",
  "cloudflare_workers_ai",
  "cerebras",
  "scaleway",
  "tinfoil",
  "lmstudio",
  "unsloth",
  "apple_foundation",
  "litellm",
] as const;

export const PROVIDERS: Provider[] = sortProviders(_PROVIDERS, PROVIDER_ORDER);
export type ProviderId = (typeof _PROVIDERS)[number]["id"];
