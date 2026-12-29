use super::{Art, Provider};
use crate::i18n::tr;

pub const SPEECH: &[Provider] = &[
    Provider {
        id: "soniqo",
        name: "Soniqo",
        badge: Some(|| tr("On device")),
        art: Art::Icon("AudioWaveformIcon"),
        models: &[],
        links: &[],
        about: Some(|| tr("Runs entirely on your Mac. Audio never leaves this computer.")),
    },
    Provider {
        id: "apple_speech",
        name: "Apple Speech",
        badge: Some(|| tr("On device")),
        art: Art::Mark("apple_speech.svg"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr("Uses the speech recognition built into macOS. Audio stays on this Mac.")
        }),
    },
    Provider {
        id: "gguf",
        name: "transcribe.cpp",
        badge: Some(|| tr("On device")),
        art: Art::Icon("PackageIcon"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr(
                "Download an open speech model and run it with transcribe.cpp on this computer, so audio never leaves it. It transcribes after the recording. Models download from Hugging Face only when you ask, under the license shown with each.",
            )
        }),
    },
    Provider {
        id: "local_file",
        name: "BYO-model",
        badge: Some(|| tr("On device")),
        art: Art::Icon("CpuIcon"),
        models: &["local-file"],
        links: &[],
        about: Some(|| {
            tr(
                "Use a whisper.cpp `.bin` or GGUF `.gguf` model file you already have. It runs on this computer after each recording.",
            )
        }),
    },
    Provider {
        id: "deepgram",
        name: "Deepgram",
        badge: None,
        art: Art::Mark("deepgram.svg"),
        models: &[
            "flux-general-multi",
            "flux-general-en",
            "nova-3-general",
            "nova-3-medical",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://developers.deepgram.com/docs/models-languages-overview",
            ),
            (|| tr("API setup"), "https://console.deepgram.com/"),
        ],
        about: Some(|| {
            tr(
                "Use [Deepgram](https://deepgram.com) for transcriptions. If you want to use a [Dedicated](https://developers.deepgram.com/reference/custom-endpoints#deepgram-dedicated-endpoints) or [EU](https://developers.deepgram.com/reference/custom-endpoints#eu-endpoints) endpoint, or a Deepgram-compatible server on this computer or your local network, you can do that in the **advanced** section.",
            )
        }),
    },
    Provider {
        id: "assemblyai",
        name: "AssemblyAI",
        badge: None,
        art: Art::Picture("assemblyai.svg"),
        models: &[
            "assemblyai-stt-3-7",
            "assemblyai-stt-3-7-realtime",
            "universal-3-5-pro",
            "universal-3-5-pro-realtime",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://www.assemblyai.com/docs/speech-to-text",
            ),
            (|| tr("API setup"), "https://www.assemblyai.com/dashboard"),
        ],
        about: Some(|| tr("Use [AssemblyAI](https://www.assemblyai.com) for transcriptions.")),
    },
    Provider {
        id: "openai",
        name: "OpenAI",
        badge: None,
        art: Art::Mark("openai.svg"),
        models: &[
            "gpt-live-transcribe",
            "gpt-transcribe",
            "gpt-4o-transcribe-diarize",
            "whisper-1",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://platform.openai.com/docs/guides/speech-to-text",
            ),
            (|| tr("API setup"), "https://platform.openai.com/api-keys"),
        ],
        about: Some(|| tr("Use [OpenAI](https://openai.com) for transcriptions.")),
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("openrouter.svg"),
        models: &[
            "openai/gpt-transcribe",
            "mistralai/voxtral-mini-transcribe",
            "openai/whisper-large-v3-turbo",
            "openai/whisper-large-v3",
            "fish-audio/transcribe-1",
            "x-ai/grok-stt-1.0",
            "deepgram/nova-3",
            "microsoft/mai-transcribe-2",
            "microsoft/mai-transcribe-1.5",
            "nvidia/parakeet-tdt-0.6b-v3",
            "qwen/qwen3-asr-flash-2026-02-10",
            "qwen/qwen3-asr-1.7b",
            "qwen/qwen3-asr-0.6b",
            "nvidia/nemotron-3.5-asr-streaming-multilingual-0.6b",
            "mistralai/voxtral-small-24b-2507-stt",
            "mistralai/voxtral-mini-3b-2507",
            "google/chirp-3",
            "openai/whisper-1",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://openrouter.ai/models?output_modalities=transcription",
            ),
            (|| tr("API setup"), "https://openrouter.ai/settings/keys"),
        ],
        about: Some(|| {
            tr(
                "Use [OpenRouter](https://openrouter.ai) to transcribe with supported speech-to-text models through one API key. OpenRouter transcription runs after recording.",
            )
        }),
    },
    Provider {
        id: "dashscope",
        name: "Alibaba Cloud Model Studio",
        badge: None,
        art: Art::Picture("alibaba_cloud.svg"),
        models: &[
            "qwen-audio-3.1-asr-flash-streaming",
            "qwen3-asr-flash-realtime",
            "qwen3-asr-flash-realtime-2026-02-10",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://www.alibabacloud.com/help/en/model-studio/real-time-speech-recognition-user-guide",
            ),
            (
                || tr("API setup"),
                "https://www.alibabacloud.com/help/en/model-studio/get-api-key",
            ),
        ],
        about: Some(|| {
            tr(
                "Use Alibaba Cloud Model Studio's Qwen ASR for **live transcription**. The default endpoint is the Singapore region; change it under Advanced when your API key belongs to another region.",
            )
        }),
    },
    Provider {
        id: "zai",
        name: "Z.AI",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("zai.svg"),
        models: &["glm-asr-2512"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.z.ai/guides/audio/glm-asr-2512",
            ),
            (
                || tr("API setup"),
                "https://docs.z.ai/api-reference/introduction",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Z.AI GLM ASR](https://docs.z.ai/guides/audio/glm-asr-2512) for batch transcription. Librelog automatically splits recordings to fit Z.AI's 30-second upload limit.",
            )
        }),
    },
    Provider {
        id: "siliconflow",
        name: "SiliconFlow",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("siliconflow.svg"),
        models: &["FunAudioLLM/SenseVoiceSmall", "TeleAI/TeleSpeechASR"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.siliconflow.com/en/api-reference/audio/create-audio-transcriptions",
            ),
            (
                || tr("API setup"),
                "https://docs.siliconflow.com/en/userguide/quickstart",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [SiliconFlow](https://docs.siliconflow.com/en/api-reference/audio/create-audio-transcriptions) for batch transcription. The default endpoint is the international service; use `https://api.siliconflow.cn/v1` under Advanced for a China-region API key.",
            )
        }),
    },
    Provider {
        id: "google_generative_ai",
        name: "Google Gemini",
        badge: None,
        art: Art::Picture("google_generative_ai.svg"),
        models: &[
            "gemini-transcribe-live-1",
            "gemini-transcribe-1",
            "gemini-3.5-transcribe-live",
            "gemini-3.5-transcribe",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://ai.google.dev/gemini-api/docs/models",
            ),
            (|| tr("API setup"), "https://aistudio.google.com/api-keys"),
        ],
        about: Some(|| {
            tr(
                "Use [Gemini Transcribe](https://blog.google/innovation-and-ai/models-and-research/gemini-models/gemini-transcribe-1/) with a Google AI Studio API key. **Transcribe Live 1** captions during recording (sessions last up to 10 minutes). **Transcribe 1** runs after recording with speaker labels and word timestamps; Librelog splits files past 14 minutes. The 3.5 models they succeed stay available.",
            )
        }),
    },
    Provider {
        id: "google_cloud",
        name: "Google Cloud Speech-to-Text",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("google_cloud.svg"),
        models: &["latest_long"],
        links: &[
            (
                || tr("Available models"),
                "https://cloud.google.com/speech-to-text/docs/transcription-model",
            ),
            (
                || tr("API setup"),
                "https://cloud.google.com/speech-to-text/docs/authentication",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Google Cloud Speech-to-Text](https://cloud.google.com/speech-to-text) to transcribe after recording. Long recordings are split automatically and combined into one transcript. Paste an OAuth access token in the API key field; refresh it when it expires.",
            )
        }),
    },
    Provider {
        id: "aws_transcribe",
        name: "Amazon Transcribe",
        badge: Some(|| tr("Gateway")),
        art: Art::Picture("aws_transcribe.svg"),
        models: &["amazon-transcribe"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.aws.amazon.com/transcribe/latest/dg/how-it-works.html",
            ),
            (
                || tr("API setup"),
                "https://docs.aws.amazon.com/transcribe/latest/dg/getting-started-http-websocket.html",
            ),
        ],
        about: Some(|| {
            tr(
                "Amazon Transcribe's native file API requires SigV4 plus an S3 object. Enter an OpenAI-compatible gateway URL that performs that AWS authentication and upload, then paste the gateway token as the API key.",
            )
        }),
    },
    Provider {
        id: "azure_speech",
        name: "Azure AI Speech",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("azure_openai.svg"),
        models: &["fast-transcription"],
        links: &[
            (
                || tr("Available models"),
                "https://learn.microsoft.com/azure/ai-services/speech-service/fast-transcription-create",
            ),
            (
                || tr("API setup"),
                "https://learn.microsoft.com/azure/ai-services/speech-service/get-started-speech-to-text",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Azure AI Speech](https://learn.microsoft.com/azure/ai-services/speech-service/rest-speech-to-text) fast transcription. Enter the regional Speech resource endpoint as the Base URL and its subscription key as the API key.",
            )
        }),
    },
    Provider {
        id: "elevenlabs",
        name: "ElevenLabs",
        badge: None,
        art: Art::Mark("elevenlabs.svg"),
        models: &[
            "scribe_v3",
            "scribe_v3_live",
            "scribe_v2",
            "scribe_v2_realtime",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://elevenlabs.io/docs/capabilities/speech-to-text",
            ),
            (
                || tr("API setup"),
                "https://elevenlabs.io/app/settings/api-keys",
            ),
        ],
        about: None,
    },
    Provider {
        id: "soniox",
        name: "Soniox",
        badge: None,
        art: Art::Black("soniox"),
        models: &["stt-rt-v5"],
        links: &[
            (
                || tr("Available models"),
                "https://soniox.com/docs/stt/models",
            ),
            (|| tr("API setup"), "https://console.soniox.com/"),
        ],
        about: Some(|| tr("Use [Soniox](https://soniox.com) for transcriptions.")),
    },
    Provider {
        id: "meta",
        name: "Meta Muse",
        badge: None,
        art: Art::Picture("meta.svg"),
        models: &["muse-voice-transcribe-1.0"],
        links: &[
            (
                || tr("Available models"),
                "https://dev.meta.ai/docs/speech-to-text",
            ),
            (|| tr("API setup"), "https://dev.meta.ai/"),
        ],
        about: None,
    },
    Provider {
        id: "speechmatics",
        name: "Speechmatics",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("speechmatics.svg"),
        models: &["enhanced", "standard"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.speechmatics.com/speech-to-text/batch/quickstart",
            ),
            (
                || tr("API setup"),
                "https://portal.speechmatics.com/settings/api-keys",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Speechmatics](https://docs.speechmatics.com/speech-to-text/batch/quickstart) enhanced batch transcription. The default endpoint uses the EU region and can be changed under Advanced.",
            )
        }),
    },
    Provider {
        id: "groq",
        name: "Groq",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("groq.svg"),
        models: &["whisper-large-v3-turbo", "whisper-large-v3"],
        links: &[
            (
                || tr("Available models"),
                "https://console.groq.com/docs/speech-to-text",
            ),
            (|| tr("API setup"), "https://console.groq.com/keys"),
        ],
        about: None,
    },
    Provider {
        id: "mistral",
        name: "Mistral",
        badge: None,
        art: Art::Picture("mistral.svg"),
        models: &["voxtral-mini-2602", "voxtral-mini-transcribe-realtime-2602"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.mistral.ai/capabilities/audio/",
            ),
            (|| tr("API setup"), "https://console.mistral.ai/api-keys"),
        ],
        about: Some(|| {
            tr(
                "Use [Mistral](https://mistral.ai) for transcriptions. Keep the Base URL as `https://api.mistral.ai/v1` (change it under Advanced if you pasted a transcriptions endpoint). **Voxtral Mini Transcribe 2** transcribes after recording; the realtime model is for live captions.",
            )
        }),
    },
    Provider {
        id: "revai",
        name: "Rev AI",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("revai.svg"),
        models: &["machine"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.rev.ai/api/asynchronous/get-started",
            ),
            (|| tr("API setup"), "https://www.rev.ai/access_token"),
        ],
        about: Some(|| {
            tr(
                "Use [Rev AI](https://docs.rev.ai/api/asynchronous/get-started) asynchronous transcription. Librelog uploads the recording, waits for the job, and retrieves word timestamps and speaker labels.",
            )
        }),
    },
    Provider {
        id: "gladia",
        name: "Gladia",
        badge: None,
        art: Art::Mark("gladia.svg"),
        models: &["solaria-3", "solaria-1"],
        links: &[
            (|| tr("Available models"), "https://docs.gladia.io/"),
            (|| tr("API setup"), "https://app.gladia.io/"),
        ],
        about: Some(|| tr("Use [Gladia](https://www.gladia.io) for transcriptions.")),
    },
    Provider {
        id: "cartesia",
        name: "Cartesia",
        badge: None,
        art: Art::Mark("cartesia.svg"),
        models: &["ink-2"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.cartesia.ai/api-reference/stt/transcribe",
            ),
            (|| tr("API setup"), "https://play.cartesia.ai/keys"),
        ],
        about: None,
    },
    Provider {
        id: "cloudflare_workers_ai",
        name: "Cloudflare Workers AI",
        badge: None,
        art: Art::Picture("cloudflare_workers_ai.svg"),
        models: &["nova-3"],
        links: &[
            (
                || tr("Available models"),
                "https://developers.cloudflare.com/workers-ai/models/nova-3/",
            ),
            (
                || tr("API setup"),
                "https://developers.cloudflare.com/workers-ai/",
            ),
        ],
        about: Some(|| {
            tr(
                "Use a [Cloudflare Workers AI](https://developers.cloudflare.com/workers-ai/) endpoint that exposes Deepgram-compatible Nova-3 transcription.",
            )
        }),
    },
    Provider {
        id: "together",
        name: "Together AI",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("together.svg"),
        models: &[
            "openai/whisper-large-v3",
            "nvidia/parakeet-tdt-0.6b-v3",
            "nvidia/nemotron-3.5-asr-streaming-0.6b",
            "nvidia/nemotron-3-asr-streaming-0.6b",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://docs.together.ai/docs/inference/transcription/overview",
            ),
            (
                || tr("API setup"),
                "https://api.together.ai/settings/api-keys",
            ),
        ],
        about: None,
    },
    Provider {
        id: "xai",
        name: "xAI",
        badge: None,
        art: Art::Mark("xai.svg"),
        models: &["xai-stt"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.x.ai/developers/model-capabilities/audio/speech-to-text",
            ),
            (|| tr("API setup"), "https://console.x.ai/"),
        ],
        about: None,
    },
    Provider {
        id: "smallestai",
        name: "Smallest AI",
        badge: None,
        art: Art::Mark("smallestai.svg"),
        models: &["pulse", "pulse-pro"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.smallest.ai/models/documentation/speech-to-text-pulse/overview",
            ),
            (
                || tr("API setup"),
                "https://app.smallest.ai/dashboard/api-keys",
            ),
        ],
        about: None,
    },
    Provider {
        id: "wisprflow",
        name: "Wispr Flow",
        badge: None,
        art: Art::Picture("wisprflow.png"),
        models: &["flow"],
        links: &[
            (
                || tr("API documentation"),
                "https://api-docs.wisprflow.ai/introduction",
            ),
            (|| tr("API Keys"), "https://platform.wisprflow.ai"),
        ],
        about: None,
    },
    Provider {
        id: "inworld",
        name: "Inworld",
        badge: None,
        art: Art::Picture("inworld.png"),
        models: &["inworld/inworld-stt-1"],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.inworld.ai/stt/overview",
            ),
            (|| tr("API setup"), "https://platform.inworld.ai/"),
        ],
        about: Some(|| {
            tr(
                "Use [Inworld Realtime STT](https://docs.inworld.ai/stt/overview) for live transcription. Paste the Base64 API credentials from Inworld Portal as-is; do not encode them again.",
            )
        }),
    },
    Provider {
        id: "gradium",
        name: "Gradium",
        badge: None,
        art: Art::Mark("gradium.svg"),
        models: &["default"],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.gradium.ai/guides/speech-to-text",
            ),
            (
                || tr("API setup"),
                "https://docs.gradium.ai/guides/introduction",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Gradium STT](https://docs.gradium.ai/guides/speech-to-text) for live transcription in English, French, Spanish, Portuguese, or German.",
            )
        }),
    },
    Provider {
        id: "modulate",
        name: "Modulate",
        badge: None,
        art: Art::Picture("modulate.png"),
        models: &[
            "velma-2-stt-streaming-multilingual-vfast",
            "velma-2-stt-streaming-english-v2",
        ],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.modulate.ai/get-started/stt",
            ),
            (|| tr("API setup"), "https://platform.modulate.ai/"),
        ],
        about: Some(|| {
            tr(
                "Use [Modulate](https://docs.modulate.ai/get-started/stt) for live transcription. The multilingual model supports 25 European languages; the English model supports English only. Speaker labels identify up to four speakers with the multilingual model.",
            )
        }),
    },
    Provider {
        id: "alebex",
        name: "Alebex",
        badge: None,
        art: Art::Picture("alebex.svg"),
        models: &["alebex-asr"],
        links: &[
            (
                || tr("API documentation"),
                "https://www.alebex.ai/models-speech-to-text",
            ),
            (
                || tr("API setup"),
                "https://www.alebex.ai/models-api-access",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Alebex STT](https://www.alebex.ai/models-speech-to-text) with the speech-to-text token from your developer account.",
            )
        }),
    },
    Provider {
        id: "nvidia",
        name: "NVIDIA Speech NIM",
        badge: Some(|| tr("Self-hosted")),
        art: Art::Picture("nvidia.svg"),
        models: &["nemotron-asr-streaming"],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.nvidia.com/nim/speech/latest/reference/api-references/asr/realtime-asr.html",
            ),
            (
                || tr("API setup"),
                "https://docs.nvidia.com/nim/speech/latest/get-started/tutorials/asr.html",
            ),
        ],
        about: Some(|| {
            tr(
                "Connect to your [NVIDIA Speech NIM](https://docs.nvidia.com/nim/speech/latest/get-started/tutorials/asr.html) WebSocket server, for example `http://localhost:9000`. Choose the model served by your deployment. The API key is optional for servers without authentication. This requires a deployed NIM server; NVIDIA's hosted gRPC endpoint is not supported here.",
            )
        }),
    },
    Provider {
        id: "openai_compatible",
        name: "OpenAI-compatible",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("openai.svg"),
        models: &[],
        links: &[],
        about: Some(|| {
            tr(
                "Point this at a server of your own that speaks OpenAI's `/audio/transcriptions` API, such as speaches, LocalAI or a whisper.cpp server. Enter its base URL (for example `http://192.168.1.10:8000/v1`), an API key if it asks for one, and the model name it serves. It transcribes after recording, not live.",
            )
        }),
    },
    Provider {
        id: "litellm",
        name: "LiteLLM",
        badge: Some(|| tr("After recording")),
        art: Art::Icon("Plug01Icon"),
        models: &[],
        links: &[(
            || tr("Transcription models"),
            "https://docs.litellm.ai/docs/audio_transcription",
        )],
        about: Some(|| {
            tr(
                "One [LiteLLM proxy](https://docs.litellm.ai/docs/audio_transcription) for transcription, chat and summaries. Enter its address, for example `http://localhost:4000/v1`, and a key under Advanced if it asks for one. Intelligence uses the same address and key. Its transcription models appear below and run after recording, not live.",
            )
        }),
    },
    Provider {
        id: "amazon_bedrock",
        name: "Amazon Bedrock",
        badge: Some(|| tr("Gateway")),
        art: Art::Picture("amazon_bedrock.svg"),
        models: &["amazon.nova-2-sonic-v1:0"],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.aws.amazon.com/nova/latest/nova2-userguide/sonic-getting-started.html",
            ),
            (
                || tr("API setup"),
                "https://docs.aws.amazon.com/bedrock/latest/userguide/models-api-compatibility.html",
            ),
        ],
        about: Some(|| {
            tr(
                "Enter an OpenAI-compatible transcription gateway URL and its token. The gateway must expose `/audio/transcriptions` and translate file audio into Nova Sonic's AWS bidirectional stream. Native Bedrock endpoints and Bedrock API keys do not work here.",
            )
        }),
    },
    Provider {
        id: "nari",
        name: "Nari Labs",
        badge: None,
        art: Art::Picture("nari.png"),
        models: &["qwen3-asr-fast", "qwen3-asr"],
        links: &[
            (
                || tr("Models & Pricing"),
                "https://docs.narilabs.com/models-and-pricing",
            ),
            (|| tr("API Keys"), "https://app.narilabs.com/keys"),
        ],
        about: None,
    },
    Provider {
        id: "pyannote",
        name: "pyannoteAI",
        badge: Some(|| tr("After recording")),
        art: Art::Black("pyannote"),
        models: &["parakeet-tdt-0.6b-v3", "faster-whisper-large-v3-turbo"],
        links: &[
            (|| tr("Available models"), "https://docs.pyannote.ai/"),
            (|| tr("API setup"), "https://dashboard.pyannote.ai/"),
        ],
        about: None,
    },
    Provider {
        id: "cohere",
        name: "Cohere",
        badge: Some(|| tr("After recording")),
        art: Art::Picture("cohere.svg"),
        models: &[
            "cohere-transcribe-2.0",
            "cohere-transcribe-2.0-nano",
            "cohere-transcribe-03-2026",
            "cohere-transcribe-arabic-07-2026",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://docs.cohere.com/docs/transcribe",
            ),
            (|| tr("API setup"), "https://dashboard.cohere.com/api-keys"),
        ],
        about: Some(|| {
            tr(
                "Use [Cohere Transcribe](https://docs.cohere.com/docs/transcribe) for batch transcription. Files must be 25 MB or smaller and use one selected language. Cohere does not return timestamps or speaker labels, so Librelog estimates word timing.",
            )
        }),
    },
    Provider {
        id: "aquavoice",
        name: "AquaVoice",
        badge: Some(|| tr("After recording")),
        art: Art::Black("aquavoice"),
        models: &["avalon-v1.5"],
        links: &[
            (
                || tr("Available models"),
                "https://aquavoice.com/avalon-api/docs",
            ),
            (
                || tr("API setup"),
                "https://app.aquavoice.com/api-dashboard",
            ),
        ],
        about: None,
    },
    Provider {
        id: "fishaudio",
        name: "Fish Audio",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("fishaudio.svg"),
        models: &["transcribe-2-pro", "transcribe-1-pro"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.fish.audio/api-reference/endpoint/openapi-v1/speech-to-text",
            ),
            (|| tr("API setup"), "https://fish.audio/app/api-keys/"),
        ],
        about: Some(|| {
            tr(
                "Use [Fish Audio](https://fish.audio) directly to transcribe after recording, with speaker labels. **Transcribe 2 Pro** receives the meeting title, participants and Dictionary terms as key terms. Fish Audio accepts up to 60 minutes per request, so Librelog sends longer recordings in parts.",
            )
        }),
    },
    Provider {
        id: "scaleway",
        name: "Scaleway",
        badge: Some(|| tr("After recording")),
        art: Art::Mark("scaleway.svg"),
        models: &["whisper-large-v3"],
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
                "Use [Scaleway Generative APIs](https://www.scaleway.com/en/docs/generative-apis/) with your own API secret key to transcribe after recording. Librelog sends the selected language and the meeting title, participants and Dictionary terms as hints. A project-scoped endpoint (`https://api.scaleway.ai/<project-id>/v1`) also works as the Base URL.",
            )
        }),
    },
    Provider {
        id: "sarvam",
        name: "Sarvam AI",
        badge: Some(|| tr("After recording")),
        art: Art::Icon("AudioWaveformIcon"),
        models: &["saaras:v3", "saarika:v2.5"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.sarvam.ai/api-reference-docs/speech-to-text/transcribe",
            ),
            (|| tr("API setup"), "https://dashboard.sarvam.ai/"),
        ],
        about: Some(|| {
            tr(
                "Use [Sarvam AI](https://www.sarvam.ai) Saaras or Saarika, strongest on Indian languages and English as spoken in India. Sarvam takes up to 30 seconds per request, so Librelog splits recordings automatically. With more than one spoken language selected, Sarvam detects the language itself.",
            )
        }),
    },
    Provider {
        id: "zoom_scribe",
        name: "Zoom Scribe",
        badge: None,
        art: Art::Mark("zoom_scribe.svg"),
        models: &[
            "zoom-scribe-multilingual",
            "zoom-scribe-en-pro",
            "zoom-scribe-en",
            "zoom-scribe-es",
            "zoom-scribe-pt",
            "zoom-scribe-fr",
            "zoom-scribe-de",
            "zoom-scribe-it",
            "zoom-scribe-ja",
            "zoom-scribe-zh",
            "zoom-scribe-ar",
        ],
        links: &[
            (
                || tr("Available models"),
                "https://developers.zoom.us/docs/ai-services/scribe/",
            ),
            (
                || tr("API setup"),
                "https://developers.zoom.us/docs/ai-services/",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Zoom Scribe](https://developers.zoom.us/docs/ai-services/scribe/) with your Zoom AI Services API key, live or after recording. Recordings go in parts of up to 80 seconds, because each request is limited to 2 MB. **Multilingual** detects languages automatically; the other models use their own language. The meeting title, participants and Dictionary terms are sent as vocabulary.",
            )
        }),
    },
    Provider {
        id: "corti",
        name: "Corti",
        badge: None,
        art: Art::Mark("corti.svg"),
        models: &["corti-transcribe"],
        links: &[
            (
                || tr("Supported languages"),
                "https://docs.corti.ai/stt/languages",
            ),
            (|| tr("API setup"), "https://console.corti.app/"),
        ],
        about: Some(|| {
            tr(
                "Use [Corti](https://www.corti.ai), made for medical conversations, live or after recording. Enter your client ID and client secret as the API key, with a colon between them. For the US region or a tenant other than `base`, change the Base URL under Advanced, for example `https://api.us.corti.app/your-tenant`. Choose one spoken language. After transcribing a recording, Librelog deletes it from Corti.",
            )
        }),
    },
    Provider {
        id: "speechify",
        name: "Speechify",
        badge: Some(|| tr("After recording")),
        art: Art::Icon("AudioWaveformIcon"),
        models: &["homer-1.0"],
        links: &[
            (
                || tr("API documentation"),
                "https://docs.speechify.ai/build/guides/dictation/overview",
            ),
            (
                || tr("API setup"),
                "https://docs.speechify.ai/build/guides/get-started/authentication",
            ),
        ],
        about: Some(|| {
            tr(
                "Use [Speechify](https://docs.speechify.ai/build/guides/dictation/overview) and its Homer model to dictate in English. The text appears while you speak, tidied when you stop. Meetings are transcribed after recording, without speaker names.",
            )
        }),
    },
    Provider {
        id: "tinfoil",
        name: "Tinfoil",
        badge: Some(|| tr("After recording")),
        art: Art::Icon("AudioWaveformIcon"),
        models: &["whisper-large-v3-turbo"],
        links: &[
            (
                || tr("Available models"),
                "https://docs.tinfoil.sh/models/catalog",
            ),
            (|| tr("API setup"), "https://tinfoil.sh/dashboard"),
        ],
        about: Some(|| {
            tr(
                "Use [Tinfoil](https://tinfoil.sh), which runs open models inside secure enclaves, to transcribe after recording. Librelog talks to its OpenAI-compatible API directly and does not verify the enclave attestation the way Tinfoil's own SDKs do.",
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
        about: Some(|| {
            tr(
                "Point this at any **Deepgram-compatible** endpoint, including a server on this computer or your local network.",
            )
        }),
    },
];
