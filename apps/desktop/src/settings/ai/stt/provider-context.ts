import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { ProviderId } from "./shared";

export const STT_PROVIDER_CONTEXT: Partial<
  Record<ProviderId, MessageDescriptor>
> = {
  soniqo: msg`Runs entirely on your Mac. Audio never leaves this computer.`,
  apple_speech: msg`Uses the speech recognition built into macOS. Audio stays on this Mac.`,
  gguf: msg`Download an open speech model and run it with transcribe.cpp on this computer, so audio never leaves it. During a meeting, text appears a minute at a time; the full transcript follows after the recording. Models download from Hugging Face only when you ask, under the license shown with each.`,
  local_file: msg`Use a whisper.cpp \`.bin\` or GGUF \`.gguf\` model file you already have. It runs on this computer after each recording.`,
  inworld: msg`Use [Inworld Realtime STT](https://docs.inworld.ai/stt/overview) for live transcription. Paste the Base64 API credentials from Inworld Portal as-is; do not encode them again.`,
  gradium: msg`Use [Gradium STT](https://docs.gradium.ai/guides/speech-to-text) for live transcription in English, French, Spanish, Portuguese, or German.`,
  modulate: msg`Use [Modulate](https://docs.modulate.ai/get-started/stt) for live transcription. The multilingual model supports 25 European languages; the English model supports English only. Speaker labels identify up to four speakers with the multilingual model.`,
  alebex: msg`Use [Alebex STT](https://www.alebex.ai/models-speech-to-text) with the speech-to-text token from your developer account.`,
  nvidia: msg`Connect to your [NVIDIA Speech NIM](https://docs.nvidia.com/nim/speech/latest/get-started/tutorials/asr.html) WebSocket server, for example \`http://localhost:9000\`. Choose the model served by your deployment. The API key is optional for servers without authentication. This requires a deployed NIM server; NVIDIA's hosted gRPC endpoint is not supported here.`,
  amazon_bedrock: msg`Enter an OpenAI-compatible transcription gateway URL and its token. The gateway must expose \`/audio/transcriptions\` and translate file audio into Nova Sonic's AWS bidirectional stream. Native Bedrock endpoints and Bedrock API keys do not work here.`,
  deepgram: msg`Use [Deepgram](https://deepgram.com) for transcriptions. If you want to use a [Dedicated](https://developers.deepgram.com/reference/custom-endpoints#deepgram-dedicated-endpoints) or [EU](https://developers.deepgram.com/reference/custom-endpoints#eu-endpoints) endpoint, or a Deepgram-compatible server on this computer or your local network, you can do that in the **advanced** section.`,
  soniox: msg`Use [Soniox](https://soniox.com) for transcriptions.`,
  assemblyai: msg`Use [AssemblyAI](https://www.assemblyai.com) for transcriptions.`,
  gladia: msg`Use [Gladia](https://www.gladia.io) for transcriptions.`,
  openai: msg`Use [OpenAI](https://openai.com) for transcriptions.`,
  openrouter: msg`Use [OpenRouter](https://openrouter.ai) to transcribe with supported speech-to-text models through one API key. OpenRouter transcription runs after recording.`,
  dashscope: msg`Use Alibaba Cloud Model Studio's Qwen ASR for **live transcription**. The default endpoint is the Singapore region; change it under Advanced when your API key belongs to another region.`,
  zai: msg`Use [Z.AI GLM ASR](https://docs.z.ai/guides/audio/glm-asr-2512) for batch transcription. Librelog automatically splits recordings to fit Z.AI's 30-second upload limit.`,
  siliconflow: msg`Use [SiliconFlow](https://docs.siliconflow.com/en/api-reference/audio/create-audio-transcriptions) for batch transcription. The default endpoint is the international service; use \`https://api.siliconflow.cn/v1\` under Advanced for a China-region API key.`,
  scaleway: msg`Use [Scaleway Generative APIs](https://www.scaleway.com/en/docs/generative-apis/) with your own API secret key to transcribe after recording. Librelog sends the selected language and the meeting title, participants and Dictionary terms as hints. A project-scoped endpoint (\`https://api.scaleway.ai/<project-id>/v1\`) also works as the Base URL.`,
  tinfoil: msg`Use [Tinfoil](https://tinfoil.sh), which runs open models inside secure enclaves, to transcribe after recording. Librelog talks to its OpenAI-compatible API directly and does not verify the enclave attestation the way Tinfoil's own SDKs do.`,
  fishaudio: msg`Use [Fish Audio](https://fish.audio) directly to transcribe after recording, with speaker labels. **Transcribe 2 Pro** receives the meeting title, participants and Dictionary terms as key terms. Fish Audio accepts up to 60 minutes per request, so Librelog sends longer recordings in parts.`,
  sarvam: msg`Use [Sarvam AI](https://www.sarvam.ai) Saaras or Saarika, strongest on Indian languages and English as spoken in India. Sarvam takes up to 30 seconds per request, so Librelog splits recordings automatically. With more than one spoken language selected, Sarvam detects the language itself.`,
  zoom_scribe: msg`Use [Zoom Scribe](https://developers.zoom.us/docs/ai-services/scribe/) with your Zoom AI Services API key, live or after recording. Recordings go in parts of up to 80 seconds, because each request is limited to 2 MB. **Multilingual** detects languages automatically; the other models use their own language. The meeting title, participants and Dictionary terms are sent as vocabulary.`,
  speechify: msg`Use [Speechify](https://docs.speechify.ai/build/guides/dictation/overview) and its Homer model to dictate in English. The text appears while you speak, tidied when you stop. Meetings are transcribed after recording, without speaker names.`,
  corti: msg`Use [Corti](https://www.corti.ai), made for medical conversations, live or after recording. Enter your client ID and client secret as the API key, with a colon between them. For the US region or a tenant other than \`base\`, change the Base URL under Advanced, for example \`https://api.us.corti.app/your-tenant\`. Choose one spoken language. After transcribing a recording, Librelog deletes it from Corti.`,
  cloudflare_workers_ai: msg`Use a [Cloudflare Workers AI](https://developers.cloudflare.com/workers-ai/) endpoint that exposes Deepgram-compatible Nova-3 transcription.`,
  mistral: msg`Use [Mistral](https://mistral.ai) for transcriptions. Keep the Base URL as \`https://api.mistral.ai/v1\` (change it under Advanced if you pasted a transcriptions endpoint). **Voxtral Mini Transcribe 2** transcribes after recording; the realtime model is for live captions.`,
  cohere: msg`Use [Cohere Transcribe](https://docs.cohere.com/docs/transcribe) for batch transcription. Files must be 25 MB or smaller and use one selected language. Cohere does not return timestamps or speaker labels, so Librelog estimates word timing.`,
  google_generative_ai: msg`Use [Gemini Transcribe](https://blog.google/innovation-and-ai/models-and-research/gemini-models/gemini-transcribe-1/) with a Google AI Studio API key. **Transcribe Live 1** captions during recording (sessions last up to 10 minutes). **Transcribe 1** runs after recording with speaker labels and word timestamps; Librelog splits files past 14 minutes. The 3.5 models they succeed stay available.`,
  google_cloud: msg`Use [Google Cloud Speech-to-Text](https://cloud.google.com/speech-to-text) to transcribe after recording. Long recordings are split automatically and combined into one transcript. Paste an OAuth access token in the API key field; refresh it when it expires.`,
  azure_speech: msg`Use [Azure AI Speech](https://learn.microsoft.com/azure/ai-services/speech-service/rest-speech-to-text) fast transcription. Enter the regional Speech resource endpoint as the Base URL and its subscription key as the API key.`,
  aws_transcribe: msg`Amazon Transcribe's native file API requires SigV4 plus an S3 object. Enter an OpenAI-compatible gateway URL that performs that AWS authentication and upload, then paste the gateway token as the API key.`,
  speechmatics: msg`Use [Speechmatics](https://docs.speechmatics.com/speech-to-text/batch/quickstart) enhanced batch transcription. The default endpoint uses the EU region and can be changed under Advanced.`,
  revai: msg`Use [Rev AI](https://docs.rev.ai/api/asynchronous/get-started) asynchronous transcription. Librelog uploads the recording, waits for the job, and retrieves word timestamps and speaker labels.`,
  litellm: msg`One [LiteLLM proxy](https://docs.litellm.ai/docs/audio_transcription) for transcription, chat and summaries. Enter its address, for example \`http://localhost:4000/v1\`, and a key under Advanced if it asks for one. Intelligence uses the same address and key. Its transcription models appear below and run after recording, not live.`,
  openai_compatible: msg`Point this at a server of your own that speaks OpenAI's \`/audio/transcriptions\` API, such as speaches, LocalAI or a whisper.cpp server. Enter its base URL (for example \`http://192.168.1.10:8000/v1\`), an API key if it asks for one, and the model name it serves. It transcribes after recording, not live.`,
  custom: msg`Point this at any **Deepgram-compatible** endpoint, including a server on this computer or your local network.`,
};
