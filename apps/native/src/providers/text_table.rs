use super::{Art, Provider};
use crate::i18n::tr;

pub const TEXT: &[Provider] = &[
    Provider {
        id: "claude",
        name: "Claude",
        badge: Some(|| tr("Subscription")),
        art: Art::Picture("claude.svg"),
        models: &[],
        links: &[(|| tr("Claude Pro / Max"), "https://claude.ai/upgrade")],
        about: Some(|| {
            tr(
                "Uses your **Claude Pro or Max** plan. Sign in through Connect — no Anthropic API key needed.",
            )
        }),
    },
    Provider {
        id: "chatgpt",
        name: "ChatGPT",
        badge: Some(|| tr("Subscription")),
        art: Art::Mark("openai.svg"),
        models: &[],
        links: &[(|| tr("ChatGPT plans"), "https://chatgpt.com/")],
        about: Some(|| {
            tr(
                "Uses your **ChatGPT Plus or Pro** plan. Sign in through Connect — we'll finish the handshake automatically.",
            )
        }),
    },
    Provider {
        id: "grok",
        name: "Grok",
        badge: Some(|| tr("Subscription")),
        art: Art::Mark("grok.svg"),
        models: &[],
        links: &[(|| tr("SuperGrok"), "https://grok.com/")],
        about: Some(|| {
            tr("Uses your **SuperGrok or X Premium+** plan through xAI's subscription login.")
        }),
    },
    Provider {
        id: "github_copilot",
        name: "GitHub Copilot",
        badge: Some(|| tr("Subscription")),
        art: Art::Mark("github_copilot.svg"),
        models: &[],
        links: &[(
            || tr("GitHub Copilot"),
            "https://github.com/features/copilot",
        )],
        about: Some(|| {
            tr(
                "Uses your **GitHub Copilot** plan. Approve the device code in the browser to connect.",
            )
        }),
    },
    Provider {
        id: "kimi_code",
        name: "Kimi Code",
        badge: Some(|| tr("Subscription")),
        art: Art::Mark("moonshot.svg"),
        models: &[],
        links: &[(
            || tr("Kimi Code membership"),
            "https://www.kimi.com/en/help/kimi-code/membership-guide",
        )],
        about: Some(|| {
            tr(
                "Uses your **Kimi Code** membership. Paste the coding API key from the Kimi Code console.",
            )
        }),
    },
    Provider {
        id: "openai",
        name: "OpenAI",
        badge: None,
        art: Art::Mark("openai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://platform.openai.com/docs/models",
            ),
            (|| tr("API setup"), "https://platform.openai.com/api-keys"),
        ],
        about: Some(|| tr("Paste an **API key** to pay as you go.")),
    },
    Provider {
        id: "anthropic",
        name: "Anthropic",
        badge: None,
        art: Art::Mark("anthropic.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.anthropic.com/en/docs/about-claude/models",
            ),
            (
                || tr("API setup"),
                "https://console.anthropic.com/settings/keys",
            ),
        ],
        about: Some(|| tr("Paste an **API key** to pay as you go.")),
    },
    Provider {
        id: "google_generative_ai",
        name: "Google Gemini",
        badge: None,
        art: Art::Picture("google_generative_ai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://ai.google.dev/gemini-api/docs/models",
            ),
            (|| tr("API setup"), "https://aistudio.google.com/api-keys"),
        ],
        about: Some(|| {
            tr("Visit [AI Studio](https://aistudio.google.com/api-keys) to create an API key.")
        }),
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        badge: None,
        art: Art::Picture("openrouter.svg"),
        models: &[],
        links: &[
            (|| tr("Available models"), "https://openrouter.ai/models"),
            (|| tr("API setup"), "https://openrouter.ai/settings/keys"),
        ],
        about: Some(|| {
            tr(
                "Librelog hides models without **tool support** or text input. Turn on **Show ignored models** to see them.",
            )
        }),
    },
    Provider {
        id: "venice",
        name: "Venice",
        badge: None,
        art: Art::Picture("venice.png"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.venice.ai/models/text",
            ),
            (|| tr("API setup"), "https://venice.ai/settings/api"),
        ],
        about: None,
    },
    Provider {
        id: "moonshot",
        name: "Moonshot AI",
        badge: None,
        art: Art::Mark("moonshot.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://platform.kimi.ai/docs/api/list-models",
            ),
            (|| tr("API setup"), "https://platform.kimi.ai/docs/overview"),
        ],
        about: Some(|| {
            tr(
                "Paste a Moonshot **API key**. The default endpoint is the international service and can be changed under Advanced.",
            )
        }),
    },
    Provider {
        id: "zai",
        name: "Z.AI",
        badge: None,
        art: Art::Mark("zai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.z.ai/guides/overview/overview",
            ),
            (
                || tr("API setup"),
                "https://docs.z.ai/api-reference/introduction",
            ),
        ],
        about: Some(|| {
            tr(
                "Uses Z.AI's **OpenAI-compatible GLM API**. The default endpoint is the international service and can be changed under Advanced.",
            )
        }),
    },
    Provider {
        id: "deepseek",
        name: "DeepSeek",
        badge: None,
        art: Art::Picture("deepseek.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://api-docs.deepseek.com/quick_start/pricing",
            ),
            (|| tr("API setup"), "https://platform.deepseek.com/api_keys"),
        ],
        about: None,
    },
    Provider {
        id: "alibaba_cloud",
        name: "Alibaba Cloud Model Studio",
        badge: None,
        art: Art::Picture("alibaba_cloud.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://www.alibabacloud.com/help/en/model-studio/getting-started/models",
            ),
            (
                || tr("API setup"),
                "https://www.alibabacloud.com/help/en/model-studio/base-url",
            ),
        ],
        about: Some(|| {
            tr(
                "Uses Alibaba Cloud Model Studio's **OpenAI-compatible API**. The default endpoint is the Singapore region; change the Base URL under Advanced when your API key belongs to another region.",
            )
        }),
    },
    Provider {
        id: "siliconflow",
        name: "SiliconFlow",
        badge: None,
        art: Art::Picture("siliconflow.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.siliconflow.com/en/userguide/introduction",
            ),
            (
                || tr("API setup"),
                "https://docs.siliconflow.com/en/userguide/quickstart",
            ),
        ],
        about: Some(|| {
            tr(
                "Uses SiliconFlow's **OpenAI-compatible API**. The default endpoint is the international service; use `https://api.siliconflow.cn/v1` under Advanced for a China-region API key.",
            )
        }),
    },
    Provider {
        id: "amazon_bedrock",
        name: "Amazon Bedrock",
        badge: None,
        art: Art::Picture("amazon_bedrock.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html",
            ),
            (
                || tr("API setup"),
                "https://docs.aws.amazon.com/bedrock/latest/userguide/bedrock-mantle.html",
            ),
        ],
        about: Some(|| {
            tr(
                "Enter the regional **Bedrock Mantle OpenAI-compatible URL** (for example, `https://bedrock-mantle.us-east-1.api.aws/v1`) and a Bedrock long-term API key.",
            )
        }),
    },
    Provider {
        id: "azure_openai",
        name: "Azure OpenAI",
        badge: None,
        art: Art::Picture("azure_openai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://learn.microsoft.com/azure/ai-foundry/openai/concepts/models",
            ),
            (
                || tr("API setup"),
                "https://learn.microsoft.com/azure/ai-foundry/openai/how-to/create-resource",
            ),
        ],
        about: Some(|| {
            tr(
                "Enter your **Azure OpenAI endpoint** (e.g. `https://your-resource.openai.azure.com`) as the Base URL and your **API key**. [Report issues]({ISSUES_URL})",
            )
        }),
    },
    Provider {
        id: "google_vertex_ai",
        name: "Google Vertex AI",
        badge: None,
        art: Art::Picture("google_vertex_ai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://cloud.google.com/vertex-ai/generative-ai/docs/learn/models",
            ),
            (
                || tr("API setup"),
                "https://cloud.google.com/vertex-ai/generative-ai/docs/multimodal/call-vertex-using-openai-library",
            ),
        ],
        about: Some(|| {
            tr(
                "Enter your project and location's **Vertex AI OpenAI-compatible endpoint** and a bearer access token. Vertex access tokens expire, so replace the saved token when Google Cloud refreshes it.",
            )
        }),
    },
    Provider {
        id: "azure_ai",
        name: "Azure AI Foundry",
        badge: None,
        art: Art::Picture("azure_ai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://learn.microsoft.com/azure/ai-foundry/how-to/model-catalog-overview",
            ),
            (|| tr("API setup"), "https://ai.azure.com/"),
        ],
        about: Some(|| {
            tr(
                "Enter your **Azure AI Foundry endpoint** as the Base URL and your **API key**. Supports Claude and other models deployed via Azure AI Foundry. [Report issues]({ISSUES_URL})",
            )
        }),
    },
    Provider {
        id: "groq",
        name: "Groq",
        badge: None,
        art: Art::Picture("groq.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://console.groq.com/docs/models",
            ),
            (|| tr("API setup"), "https://console.groq.com/keys"),
        ],
        about: None,
    },
    Provider {
        id: "builtin",
        name: "Built-in models",
        badge: None,
        art: Art::Icon("CpuIcon"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr(
                "- Runs a model on this computer with llama.cpp. No Ollama or LM Studio needed, and nothing leaves your computer.\n- Download a model below. It loads with the first summary, which can take a minute, and unloads after 5 idle minutes.\n- Very long meetings are read in parts, or need more memory.",
            )
        }),
    },
    Provider {
        id: "ollama",
        name: "Ollama",
        badge: None,
        art: Art::Mark("ollama.svg"),
        models: &[],
        links: &[
            (|| tr("Download Ollama"), "https://ollama.com/download"),
            (|| tr("Available models"), "https://ollama.com/library"),
            (
                || tr("Setup guide"),
                "https://github.com/Arturgrr/librelog/blob/main/docs/ai-setup.mdx#ollama",
            ),
        ],
        about: Some(|| {
            tr(
                "- Ensure Ollama is **running** (`ollama serve`)\n- Download a model below, or run `ollama pull qwen3:4b`",
            )
        }),
    },
    Provider {
        id: "xai",
        name: "xAI",
        badge: None,
        art: Art::Mark("xai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.x.ai/developers/models",
            ),
            (|| tr("API setup"), "https://console.x.ai/"),
        ],
        about: Some(|| tr("Paste an **API key** to pay as you go.")),
    },
    Provider {
        id: "mistral",
        name: "Mistral",
        badge: None,
        art: Art::Picture("mistral.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.mistral.ai/getting-started/models/",
            ),
            (|| tr("API setup"), "https://console.mistral.ai/api-keys"),
        ],
        about: None,
    },
    Provider {
        id: "meta",
        name: "Meta Muse",
        badge: None,
        art: Art::Picture("meta.svg"),
        models: &[],
        links: &[
            (|| tr("Available models"), "https://dev.meta.ai/docs/models"),
            (|| tr("API setup"), "https://dev.meta.ai/"),
        ],
        about: None,
    },
    Provider {
        id: "together",
        name: "Together AI",
        badge: None,
        art: Art::Picture("together.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.together.ai/docs/serverless-models",
            ),
            (
                || tr("API setup"),
                "https://api.together.ai/settings/api-keys",
            ),
        ],
        about: None,
    },
    Provider {
        id: "cohere",
        name: "Cohere",
        badge: None,
        art: Art::Picture("cohere.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.cohere.com/docs/models",
            ),
            (
                || tr("API setup"),
                "https://docs.cohere.com/docs/compatibility-api",
            ),
        ],
        about: None,
    },
    Provider {
        id: "fireworks",
        name: "Fireworks AI",
        badge: None,
        art: Art::Picture("fireworks.svg"),
        models: &[],
        links: &[
            (|| tr("Available models"), "https://fireworks.ai/models"),
            (|| tr("API setup"), "https://fireworks.ai/account/api-keys"),
        ],
        about: None,
    },
    Provider {
        id: "cloudflare_workers_ai",
        name: "Cloudflare Workers AI",
        badge: None,
        art: Art::Picture("cloudflare_workers_ai.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://developers.cloudflare.com/workers-ai/models/",
            ),
            (
                || tr("API setup"),
                "https://developers.cloudflare.com/workers-ai/configuration/open-ai-compatibility/",
            ),
        ],
        about: Some(|| {
            tr(
                "Enter the Workers AI **OpenAI-compatible base URL** as {workersAiBaseUrl} and use a Cloudflare API token with Workers AI access.",
            )
        }),
    },
    Provider {
        id: "cerebras",
        name: "Cerebras",
        badge: None,
        art: Art::Picture("cerebras.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://inference-docs.cerebras.ai/models/overview",
            ),
            (|| tr("API setup"), "https://cloud.cerebras.ai/"),
        ],
        about: None,
    },
    Provider {
        id: "scaleway",
        name: "Scaleway",
        badge: None,
        art: Art::Mark("scaleway.svg"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://www.scaleway.com/en/docs/generative-apis/reference-content/supported-models/",
            ),
            (
                || tr("API setup"),
                "https://console.scaleway.com/iam/api-keys",
            ),
        ],
        about: Some(|| {
            tr(
                "Uses Scaleway Generative APIs with your own API secret key. Chat and summary requests, including notes, transcripts and participants, go to `api.scaleway.ai`. A project-scoped endpoint (`https://api.scaleway.ai/<project-id>/v1`) also works under Advanced.",
            )
        }),
    },
    Provider {
        id: "tinfoil",
        name: "Tinfoil",
        badge: None,
        art: Art::Icon("ShuffleIcon"),
        models: &[],
        links: &[
            (
                || tr("Available models"),
                "https://docs.tinfoil.sh/models/catalog",
            ),
            (|| tr("API setup"), "https://tinfoil.sh/dashboard"),
        ],
        about: Some(|| {
            tr(
                "Uses Tinfoil's **OpenAI-compatible API**, which runs open models inside secure enclaves. Librelog does not verify the enclave attestation the way Tinfoil's own SDKs do.",
            )
        }),
    },
    Provider {
        id: "lmstudio",
        name: "LM Studio",
        badge: None,
        art: Art::Picture("lmstudio.svg"),
        models: &[],
        links: &[
            (|| tr("Download LM Studio"), "https://lmstudio.ai/download"),
            (|| tr("Available models"), "https://lmstudio.ai/models"),
            (
                || tr("Setup guide"),
                "https://github.com/Arturgrr/librelog/blob/main/docs/ai-setup.mdx#lm-studio",
            ),
        ],
        about: Some(|| {
            tr(
                "- Ensure LM Studio server is **running.** (Default port is 1234)\n- Enable **CORS** in LM Studio config.",
            )
        }),
    },
    Provider {
        id: "unsloth",
        name: "Unsloth",
        badge: None,
        art: Art::Picture("unsloth.png"),
        models: &[],
        links: &[
            (|| tr("Download Unsloth"), "https://unsloth.ai/docs/desktop"),
            (|| tr("Available models"), "https://huggingface.co/unsloth"),
            (
                || tr("Setup guide"),
                "https://github.com/Arturgrr/librelog/blob/main/docs/ai-setup.mdx#unsloth",
            ),
        ],
        about: Some(|| {
            tr(
                "- Ensure the Unsloth server is **running.** (Default port is 8888)\n- Paste the API key from Unsloth. It starts with `sk-unsloth-`.\n- Only models **loaded** in Unsloth show up in the list.",
            )
        }),
    },
    Provider {
        id: "apple_foundation",
        name: "Apple Intelligence",
        badge: None,
        art: Art::Mark("apple_speech.svg"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr(
                "- Uses Apple's on-device **System Language Model**.\n- Requires macOS 26 or later, a Mac that supports Apple Intelligence, and Apple Intelligence turned on.\n- This experiment is text-only and works best with shorter transcripts.",
            )
        }),
    },
    Provider {
        id: "litellm",
        name: "LiteLLM",
        badge: None,
        art: Art::Icon("Plug01Icon"),
        models: &[],
        links: &[(
            || tr("Proxy setup"),
            "https://docs.litellm.ai/docs/simple_proxy",
        )],
        about: Some(|| {
            tr(
                "One [LiteLLM proxy](https://docs.litellm.ai/docs/simple_proxy) for chat, summaries and transcription. Enter its address, for example `http://localhost:4000/v1`, and a key under Advanced if it asks for one. Transcription uses the same address and key.",
            )
        }),
    },
    Provider {
        id: "antigravity",
        name: "Google AI (Antigravity)",
        badge: Some(|| tr("Subscription")),
        art: Art::Picture("google_generative_ai.svg"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr(
                "- Uses your **Google AI Pro or Ultra** plan through Google's own Antigravity command-line tool. Summaries and chat, including notes and transcripts, go to Google through it.\n- Sign in with that tool. Librelog runs it and reads its answers, and never reads or keeps your Google sign-in.\n- Google decides whether personal plans may be used this way and can limit it or change its terms. Text only, and answers arrive all at once.",
            )
        }),
    },
    Provider {
        id: "custom",
        name: "Custom",
        badge: None,
        art: Art::Icon("ShuffleIcon"),
        models: &[],
        links: &[],
        about: Some(|| tr("We only support **OpenAI-compatible** endpoints for now.")),
    },
];
