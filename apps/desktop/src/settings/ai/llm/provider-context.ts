import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { ProviderId } from "./shared";

import { ISSUES_URL } from "~/shared/links";

const workersAiBaseUrl =
  "`https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/v1`";

export const LLM_PROVIDER_CONTEXT: Partial<
  Record<ProviderId, MessageDescriptor>
> = {
  claude: msg`Uses your **Claude Pro or Max** plan. Sign in through Connect — no Anthropic API key needed.`,
  chatgpt: msg`Uses your **ChatGPT Plus or Pro** plan. Sign in through Connect — we'll finish the handshake automatically.`,
  grok: msg`Uses your **SuperGrok or X Premium+** plan through xAI's subscription login.`,
  github_copilot: msg`Uses your **GitHub Copilot** plan. Approve the device code in the browser to connect.`,
  kimi_code: msg`Uses your **Kimi Code** membership. Paste the coding API key from the Kimi Code console.`,
  antigravity: msg`- Uses your **Google AI Pro or Ultra** plan through Google's own Antigravity command-line tool. Summaries and chat, including notes and transcripts, go to Google through it.
- Sign in with that tool. Librelog runs it and reads its answers, and never reads or keeps your Google sign-in.
- Google decides whether personal plans may be used this way and can limit it or change its terms. Text only, and answers arrive all at once.`,
  builtin: msg`- Runs a model on this Mac with llama.cpp. No Ollama or LM Studio needed, and nothing leaves your computer.
- Download a model below. It loads with the first summary or chat, which can take a minute, and unloads after 5 idle minutes.
- It reads a whole meeting at once, so very long meetings need more memory.`,
  apple_foundation: msg`- Uses Apple's on-device **System Language Model**.
- Requires macOS 26 or later, a Mac that supports Apple Intelligence, and Apple Intelligence turned on.
- This experiment is text-only and works best with shorter transcripts.`,
  lmstudio: msg`- Ensure LM Studio server is **running.** (Default port is 1234)
- Enable **CORS** in LM Studio config.`,
  ollama: msg`- Ensure Ollama is **running** (\`ollama serve\`)
- Download a model below, or run \`ollama pull qwen3:4b\``,
  unsloth: msg`- Ensure the Unsloth server is **running.** (Default port is 8888)
- Paste the API key from Unsloth. It starts with \`sk-unsloth-\`.
- Only models **loaded** in Unsloth show up in the list.`,
  litellm: msg`One [LiteLLM proxy](https://docs.litellm.ai/docs/simple_proxy) for chat, summaries and transcription. Enter its address, for example \`http://localhost:4000/v1\`, and a key under Advanced if it asks for one. Transcription uses the same address and key.`,
  custom: msg`We only support **OpenAI-compatible** endpoints for now.`,
  openrouter: msg`Librelog hides models without **tool support** or text input. Turn on **Show ignored models** to see them.`,
  openai: msg`Paste an **API key** to pay as you go.`,
  anthropic: msg`Paste an **API key** to pay as you go.`,
  xai: msg`Paste an **API key** to pay as you go.`,
  moonshot: msg`Paste a Moonshot **API key**. The default endpoint is the international service and can be changed under Advanced.`,
  zai: msg`Uses Z.AI's **OpenAI-compatible GLM API**. The default endpoint is the international service and can be changed under Advanced.`,
  alibaba_cloud: msg`Uses Alibaba Cloud Model Studio's **OpenAI-compatible API**. The default endpoint is the Singapore region; change the Base URL under Advanced when your API key belongs to another region.`,
  scaleway: msg`Uses Scaleway Generative APIs with your own API secret key. Chat and summary requests, including notes, transcripts and participants, go to \`api.scaleway.ai\`. A project-scoped endpoint (\`https://api.scaleway.ai/<project-id>/v1\`) also works under Advanced.`,
  tinfoil: msg`Uses Tinfoil's **OpenAI-compatible API**, which runs open models inside secure enclaves. Librelog does not verify the enclave attestation the way Tinfoil's own SDKs do.`,
  siliconflow: msg`Uses SiliconFlow's **OpenAI-compatible API**. The default endpoint is the international service; use \`https://api.siliconflow.cn/v1\` under Advanced for a China-region API key.`,
  azure_openai: msg`Enter your **Azure OpenAI endpoint** (e.g. \`https://your-resource.openai.azure.com\`) as the Base URL and your **API key**. [Report issues](${ISSUES_URL})`,
  azure_ai: msg`Enter your **Azure AI Foundry endpoint** as the Base URL and your **API key**. Supports Claude and other models deployed via Azure AI Foundry. [Report issues](${ISSUES_URL})`,
  google_generative_ai: msg`Visit [AI Studio](https://aistudio.google.com/api-keys) to create an API key.`,
  amazon_bedrock: msg`Enter the regional **Bedrock Mantle OpenAI-compatible URL** (for example, \`https://bedrock-mantle.us-east-1.api.aws/v1\`) and a Bedrock long-term API key.`,
  google_vertex_ai: msg`Enter your project and location's **Vertex AI OpenAI-compatible endpoint** and a bearer access token. Vertex access tokens expire, so replace the saved token when Google Cloud refreshes it.`,
  cloudflare_workers_ai: msg`Enter the Workers AI **OpenAI-compatible base URL** as ${workersAiBaseUrl} and use a Cloudflare API token with Workers AI access.`,
};
