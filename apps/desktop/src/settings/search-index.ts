import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { SettingsTab } from "~/store/zustand/tabs";

/**
 * Every setting the settings search finds, by the id its row passes to
 * `SettingRow`. One registry instead of entries beside each row: search
 * runs before any page renders, and a row's `id` prop is typed against
 * these keys, so a row cannot name a missing entry. Titles repeat the row's
 * English title exactly, so Lingui keeps one translation for both;
 * `keywords` adds other words people search for.
 */
export const SETTINGS_INDEX = {
  "start-at-login": {
    tab: "app",
    title: msg`Start Librelog at login`,
    keywords: msg`launch startup open automatically`,
  },
  "auto-update": {
    tab: "app",
    title: msg`Automatically install updates`,
    keywords: msg`update version upgrade`,
  },
  "show-in-dock": {
    tab: "app",
    title: msg`Show app in Dock`,
    keywords: msg`dock icon hide`,
  },
  "show-tray-icon": {
    tab: "app",
    title: msg`Show tray icon`,
    keywords: msg`menu bar tray icon`,
  },
  "start-in-tray": {
    tab: "app",
    title: msg`Open in the menu bar only`,
    keywords: msg`tray background hidden window launch quietly`,
  },
  backup: {
    tab: "app",
    title: msg`Backup`,
    keywords: msg`backup restore save everything one file move new computer`,
  },
  "csv-export": {
    tab: "app",
    title: msg`Export as a spreadsheet`,
    keywords: msg`csv excel sheets export meetings tasks dictations`,
  },
  "main-language": {
    tab: "app",
    title: msg`Main language`,
    keywords: msg`language locale transcription`,
  },
  "summary-language": {
    tab: "app",
    title: msg`Use main language for summaries`,
    keywords: msg`language summary`,
  },
  timezone: {
    tab: "app",
    title: msg`Timezone`,
    keywords: msg`time zone clock`,
  },
  "week-start": {
    tab: "app",
    title: msg`Week starts on`,
    keywords: msg`calendar monday sunday`,
  },
  "network-proxy": {
    tab: "app",
    title: msg`Network proxy`,
    keywords: msg`proxy direct connection firewall vpn corporate network download`,
  },
  "interface-size": {
    tab: "appearance",
    title: msg`Interface size`,
    keywords: msg`zoom scale text size bigger smaller`,
  },
  "accent-color": {
    tab: "appearance",
    title: msg`Accent color`,
    keywords: msg`color colour theme highlight blue green purple`,
  },
  "time-format": {
    tab: "appearance",
    title: msg`Use 24-hour time`,
    keywords: msg`clock time format`,
  },
  "disable-notifications": {
    tab: "notifications",
    title: msg`Disable all notifications`,
    keywords: msg`notifications mute silence`,
  },
  "summary-notification": {
    tab: "notifications",
    title: msg`Summary complete`,
    keywords: msg`notification summary ready`,
  },
  "completion-sound": {
    tab: "notifications",
    title: msg`Completion sound`,
    keywords: msg`sound chime notification`,
  },
  "microphone-detection": {
    tab: "notifications",
    title: msg`Microphone detection`,
    keywords: msg`detect meeting microphone automatic`,
  },
  "camera-detection": {
    tab: "notifications",
    title: msg`Camera detection`,
    keywords: msg`detect meeting camera webcam video call record`,
  },
  "do-not-disturb": {
    tab: "notifications",
    title: msg`Respect Do-Not-Disturb mode`,
    keywords: msg`focus do not disturb quiet`,
  },
  "enable-dictation": {
    tab: "dictation",
    title: msg`Enable dictation`,
    keywords: msg`dictation voice typing speech`,
  },
  "keep-microphone-ready": {
    tab: "dictation",
    title: msg`Keep microphone ready`,
    keywords: msg`microphone warm open latency`,
  },
  "keep-microphone-open": {
    tab: "dictation",
    title: msg`Keep microphone open after dictating`,
    keywords: msg`microphone open latency quick next dictation`,
  },
  "voice-isolation": {
    tab: "dictation",
    title: msg`Voice isolation`,
    keywords: msg`noise background voice processing mic mode`,
  },
  "noise-reduction": {
    tab: "dictation",
    title: msg`Noise reduction`,
    keywords: msg`noise background fan hum denoise suppression`,
  },
  "language-suggestions": {
    tab: "dictation",
    title: msg`Suggest another language`,
    keywords: msg`language switch detect spoken another`,
  },
  "mute-enabled": {
    tab: "dictation",
    title: msg`Hold to mute`,
    keywords: msg`mute microphone hold space pause`,
  },
  "mute-shortcut": {
    tab: "dictation",
    title: msg`Mute key`,
    keywords: msg`mute microphone hold space key shortcut`,
    shortcut: true,
  },
  "avoid-bluetooth-microphone": {
    tab: "dictation",
    title: msg`Avoid Bluetooth headset microphone`,
    keywords: msg`bluetooth headset airpods microphone`,
  },
  "clamshell-microphone": {
    tab: "dictation",
    title: msg`Microphone with the lid closed`,
    keywords: msg`clamshell lid closed laptop external display monitor microphone`,
  },
  "microphone-input-channel": {
    tab: "dictation",
    title: msg`Input channel`,
    keywords: msg`audio interface input channel mono stereo multichannel`,
  },
  "live-preview": {
    tab: "dictation",
    title: msg`Live transcript preview`,
    keywords: msg`live words streaming preview`,
  },
  "live-typing": {
    tab: "dictation",
    title: msg`Type live into the field`,
    keywords: msg`live typing type as you speak wayland linux gtk`,
  },
  "faster-live-text": {
    tab: "dictation",
    title: msg`Faster live text`,
    keywords: msg`live words latency delay preview speed`,
  },
  "dictation-sounds": {
    tab: "dictation",
    title: msg`Dictation sounds`,
    keywords: msg`sounds beep cue volume`,
  },
  "voice-filter": {
    tab: "dictation",
    title: msg`Voice filter for calls (experimental)`,
    keywords: msg`voice filter virtual microphone call muffle mute robot dictating`,
  },
  "virtual-microphone": {
    tab: "dictation",
    title: msg`Librelog Microphone`,
    keywords: msg`virtual microphone driver install remove call app`,
  },
  "voice-filter-mode": {
    tab: "dictation",
    title: msg`Filter`,
    keywords: msg`voice filter mode muffled quiet muted robot preview`,
  },
  "dictation-sound-output": {
    tab: "dictation",
    title: msg`Play sounds on`,
    keywords: msg`sound output device speaker headphones`,
  },
  "dictation-indicator": {
    tab: "dictation",
    title: msg`Dictation indicator`,
    keywords: msg`indicator overlay hud notch`,
  },
  "indicator-follows-pointer": {
    tab: "dictation",
    title: msg`Indicator follows the pointer`,
    keywords: msg`indicator hud mouse cursor pointer monitor display`,
  },
  "indicator-height": {
    tab: "dictation",
    title: msg`Indicator height`,
    keywords: msg`indicator hud dock taskbar bottom gap offset`,
  },
  "dictation-hud-size": {
    tab: "dictation",
    title: msg`Indicator size`,
    keywords: msg`indicator hud size bigger smaller scale`,
  },
  "dictation-hud-opacity": {
    tab: "dictation",
    title: msg`Indicator opacity`,
    keywords: msg`indicator hud opacity transparency transparent`,
  },
  "dictation-hud-color": {
    tab: "dictation",
    title: msg`Indicator color`,
    keywords: msg`indicator hud color colour accent`,
  },
  "dictation-hud-still": {
    tab: "dictation",
    title: msg`Still indicator`,
    keywords: msg`indicator hud animation motion still reduce`,
  },
  "while-dictating": {
    tab: "dictation",
    title: msg`While dictating`,
    keywords: msg`pause mute lower music media`,
  },
  "dictation-output": {
    tab: "dictation",
    title: msg`Output`,
    keywords: msg`paste type insert clipboard copy`,
  },
  "dictation-output-file": {
    tab: "dictation",
    title: msg`Dictation file`,
    keywords: msg`file append log notes txt markdown output`,
  },
  "return-to-app": {
    tab: "dictation",
    title: msg`Return to the app you started in`,
    keywords: msg`focus switch app paste`,
  },
  "paste-last-shortcut": {
    tab: "dictation",
    title: msg`Paste last dictation shortcut`,
    keywords: msg`paste again repeat shortcut`,
    shortcut: true,
  },
  "paste-raw-shortcut": {
    tab: "dictation",
    title: msg`Paste last dictation as heard`,
    keywords: msg`paste raw original unprocessed shortcut`,
    shortcut: true,
  },
  "repeat-dictation-shortcut": {
    tab: "dictation",
    title: msg`Repeat last dictation`,
    keywords: msg`repeat again reprocess redo shortcut`,
    shortcut: true,
  },
  "scratchpad-shortcut": {
    tab: "dictation",
    title: msg`Scratchpad`,
    keywords: msg`floating notes window quick note always on top shortcut tabs`,
  },
  "coding-task-shortcut": {
    tab: "developers",
    title: msg`Speak a task`,
    keywords: msg`coding agent claude code codex opencode voice terminal shortcut`,
  },
  "mcp-http": {
    tab: "developers",
    title: msg`Serve MCP on this computer`,
    keywords: msg`mcp http agent url token server port`,
  },
  "undo-dictation-shortcut": {
    tab: "dictation",
    title: msg`Undo last dictation`,
    keywords: msg`undo erase remove delete last dictation shortcut`,
  },
  "keep-last-on-clipboard": {
    tab: "dictation",
    title: msg`Keep last dictation on the clipboard`,
    keywords: msg`clipboard copy`,
  },
  "add-copied-text": {
    tab: "dictation",
    title: msg`Add text copied while dictating`,
    keywords: msg`clipboard copy link paste append`,
  },
  "switch-preset-shortcut": {
    tab: "dictation",
    title: msg`Switch preset shortcut`,
    keywords: msg`preset model language switch`,
    shortcut: true,
  },
  "switch-with-keyboard-layout": {
    tab: "dictation",
    title: msg`Switch with keyboard layout`,
    keywords: msg`keyboard layout input source language`,
  },
  "send-after-pasting": {
    tab: "dictation",
    title: msg`Send after pasting`,
    keywords: msg`enter return submit send`,
  },
  "send-key": {
    tab: "dictation",
    title: msg`Key that sends`,
    keywords: msg`send enter return ctrl command cmd chat`,
  },
  "insert-method": {
    tab: "dictation",
    title: msg`Insert text by`,
    keywords: msg`paste type clipboard control shift insert remote desktop keys method`,
  },
  "type-in-terminals": {
    tab: "dictation",
    title: msg`Type into terminals`,
    keywords: msg`terminal claude code codex agent pasted text lines`,
  },
  "shift-enter": {
    tab: "dictation",
    title: msg`New lines as Shift+Enter`,
    keywords: msg`line break newline paragraph enter chat send`,
  },
  "remove-hesitations": {
    tab: "dictation",
    title: msg`Remove hesitations`,
    keywords: msg`filler um uh words`,
  },
  "spoken-formatting": {
    tab: "dictation",
    title: msg`Spoken formatting`,
    keywords: msg`new line paragraph commands`,
  },
  "spoken-symbols": {
    tab: "dictation",
    title: msg`Spoken symbols`,
    keywords: msg`punctuation symbols comma period`,
  },
  "spoken-emoji": {
    tab: "dictation",
    title: msg`Spoken emoji`,
    keywords: msg`emoji emoticon smiley thumbs up`,
  },
  "spoken-acronyms": {
    tab: "dictation",
    title: msg`Spelled acronyms`,
    keywords: msg`acronym letters spell initials abbreviation`,
  },
  "spoken-disfluencies": {
    tab: "dictation",
    title: msg`Clean up what I say`,
    keywords: msg`disfluencies repetitions false starts corrections stutter cleanup tagger`,
  },
  "symbols-after-a-word": {
    tab: "dictation",
    title: msg`Symbols after a trigger word`,
    keywords: msg`symbol trigger punctuation code comma colon custom`,
  },
  "code-commands": {
    tab: "dictation",
    title: msg`Slash commands and file mentions`,
    keywords: msg`slash command mention file code terminal editor agent`,
  },
  paragraphs: {
    tab: "dictation",
    title: msg`Paragraphs`,
    keywords: msg`paragraph long text blocks line breaks`,
  },
  "skip-ai-for-short-dictations": {
    tab: "dictation",
    title: msg`Skip AI for short dictations`,
    keywords: msg`short quick fast instant words cleanup`,
  },
  "audio-model-dictation": {
    tab: "dictation",
    title: msg`Transcribe and clean in one step`,
    keywords: msg`multimodal audio model gemini gpt audio one step experimental`,
  },
  "show-what-changed": {
    tab: "dictation",
    title: msg`Show what changed`,
    keywords: msg`diff changes edits notification cleanup`,
  },
  "more-context": {
    tab: "dictation",
    title: msg`More context for cleanup`,
    keywords: msg`clipboard selection recent dictations context`,
  },
  "writing-style": {
    tab: "dictation",
    title: msg`Writing style`,
    keywords: msg`style tone casual formal`,
  },
  "chinese-script": {
    tab: "dictation",
    title: msg`Chinese characters`,
    keywords: msg`chinese simplified traditional mandarin 中文 简体 繁體 convert`,
  },
  "chinese-spacing": {
    tab: "dictation",
    title: msg`Space Chinese from English`,
    keywords: msg`chinese english mixed spacing pangu`,
  },
  "learn-punctuation": {
    tab: "dictation",
    title: msg`Learn my punctuation`,
    keywords: msg`punctuation period comma habits corrections learn`,
  },
  "spoken-mode-switch": {
    tab: "dictation",
    title: msg`Choose a mode by voice`,
    keywords: msg`mode switch spoken word voice trigger`,
  },
  "voice-commands": {
    tab: "dictation",
    title: msg`Voice commands`,
    keywords: msg`command open app scroll go back control computer`,
  },
  "clean-up-with-ai": {
    tab: "dictation",
    title: msg`Clean up with AI`,
    keywords: msg`cleanup grammar AI rewrite`,
  },
  "cleanup-prompts": {
    tab: "dictation",
    title: msg`Cleanup prompts`,
    keywords: msg`prompt email summarize summary agent rewrite custom`,
  },
  "dictation-scripts": {
    tab: "dictation",
    title: msg`Scripts`,
    keywords: msg`script typescript javascript code custom transformation`,
  },
  "neutral-voice": {
    tab: "dictation",
    title: msg`Neutral voice`,
    keywords: msg`neutral plain anonymous style privacy rewrite local`,
  },
  "rewrite-by-voice": {
    tab: "dictation",
    title: msg`Rewrite by voice`,
    keywords: msg`voice command rewrite AI`,
  },
  "answer-panel": {
    tab: "dictation",
    title: msg`Answer questions in a panel`,
    keywords: msg`assistant question ask voice floating panel answer experimental`,
  },
  "translate-dictation": {
    tab: "dictation",
    title: msg`Translate dictation`,
    keywords: msg`translation language translate output English Portuguese`,
  },
  "edit-selection-by-voice": {
    tab: "dictation",
    title: msg`Edit selected text by voice`,
    keywords: msg`selection edit voice AI`,
  },
  "voice-edit-preview": {
    tab: "dictation",
    title: msg`Preview edits by voice`,
    keywords: msg`voice edit draft panel confirm insert rewrite selection`,
  },
  "use-screen": {
    tab: "dictation",
    title: msg`Use what's on screen`,
    keywords: msg`screen context window names`,
  },
  "read-screen-pictures": {
    tab: "dictation",
    title: msg`Read apps that hide their text`,
    keywords: msg`screen ocr picture text recognition context remote desktop`,
  },
  "learn-from-corrections": {
    tab: "dictation",
    title: msg`Learn from your corrections`,
    keywords: msg`corrections dictionary learn`,
  },
  "dictionary-strength": {
    tab: "dictionary",
    title: msg`Strength`,
    keywords: msg`vocabulary boost weight terms keywords`,
  },
  "dictionary-close-matches": {
    tab: "dictionary",
    title: msg`Close matches in dictation`,
    keywords: msg`fuzzy similar sounds like misspelled spelling phonetic`,
  },
  "dictation-retention": {
    tab: "dictation-history",
    title: msg`Keep dictations for`,
    keywords: msg`history retention delete days`,
  },
  "dictation-history-max-count": {
    tab: "dictation",
    title: msg`Keep at most`,
    keywords: msg`history size limit maximum dictations pin pinned`,
  },
  "keep-audio": {
    tab: "dictation-history",
    title: msg`Keep dictation audio`,
    keywords: msg`recording audio wav history`,
  },
  "dictation-audio-retention": {
    tab: "dictation-history",
    title: msg`Keep audio for`,
    keywords: msg`audio recording retention delete days storage`,
  },
  "dictation-audio-max-size": {
    tab: "dictation-history",
    title: msg`Most audio kept`,
    keywords: msg`audio size limit gb disk storage zip export`,
  },
  autocomplete: {
    tab: "dictation",
    title: msg`Autocomplete`,
    keywords: msg`suggest continue sentence text prediction predictive typing any app tab ghost`,
  },
  "autocomplete-shortcut": {
    tab: "dictation",
    title: msg`Accept a suggestion`,
    keywords: msg`autocomplete tab key shortcut insert`,
    shortcut: true,
  },
  "autocomplete-window-text": {
    tab: "dictation",
    title: msg`Use the window's text`,
    keywords: msg`autocomplete context screen window suggestions`,
  },
  "wake-word": {
    tab: "dictation",
    title: msg`Wake word`,
    keywords: msg`hey voice activation always listening hands-free phrase start stop`,
  },
  "stop-on-silence": {
    tab: "dictation",
    title: msg`Stop when you stop talking`,
    keywords: msg`silence quiet pause automatic stop hands-free`,
  },
  "speech-detection-sensitivity": {
    tab: "dictation",
    title: msg`Speech detection sensitivity`,
    keywords: msg`vad voice activity detection threshold noise sensitive`,
  },
  "speech-detection-silence": {
    tab: "dictation",
    title: msg`Silence that ends speech`,
    keywords: msg`vad pause silence min milliseconds`,
  },
  "send-by-voice": {
    tab: "dictation",
    title: msg`Send by voice`,
    keywords: msg`send it enter return message phrase`,
  },
  "keep-cancelled-dictations": {
    tab: "dictation-history",
    title: msg`Keep cancelled dictations`,
    keywords: msg`cancel recover undo history audio`,
  },
  "history-excluded-apps": {
    tab: "dictation-history",
    title: msg`Never save dictations from`,
    keywords: msg`password manager privacy exclude apps history`,
  },
  "always-record-apps": {
    tab: "meetings",
    title: msg`Always record calls from`,
    keywords: msg`automatic recording start zoom meet teams slack`,
  },
  "forgot-to-record": {
    tab: "meetings",
    title: msg`Record when you forgot to`,
    keywords: msg`forgot record automatically countdown cancel microphone call`,
  },
  "watched-folder": {
    tab: "meetings",
    title: msg`Transcribe audio from a folder`,
    keywords: msg`watched folder voice memos import automatic phone`,
  },
  "sample-meetings": {
    tab: "meetings",
    title: msg`Sample meetings`,
    keywords: msg`demo example sample meetings try test onboarding`,
  },
  "import-recordings": {
    tab: "meetings",
    title: msg`Import recordings`,
    keywords: msg`import audio video files batch queue url link download transcribe`,
  },
  "import-apps": {
    tab: "meetings",
    title: msg`Import from other apps`,
    keywords: msg`import granola otter fireflies word pdf docx txt markdown subtitles migrate transcripts`,
  },
  "stop-when-meeting-ends": {
    tab: "meetings",
    title: msg`Stop when meeting ends`,
    keywords: msg`stop recording call ends automatic`,
  },
  "capture-shared-screens": {
    tab: "meetings",
    title: msg`Capture shared screens in Memos`,
    keywords: msg`screen share screenshot slides`,
  },
  "describe-shared-screens": {
    tab: "meetings",
    title: msg`Describe shared screens`,
    keywords: msg`screen share vision model description image slides`,
  },
  "meeting-screen-video": {
    tab: "meetings",
    title: msg`Record the screen in meetings`,
    keywords: msg`screen video recording meeting record display note experimental`,
  },
  "auto-summary": {
    tab: "meetings",
    title: msg`Summarize automatically`,
    keywords: msg`summary automatic generate meeting ends`,
  },
  "suggest-folder": {
    tab: "meetings",
    title: msg`Suggest a folder`,
    keywords: msg`folder file organize summary AI move`,
  },
  "meeting-shortcut": {
    tab: "meetings",
    title: msg`Meeting shortcut`,
    keywords: msg`shortcut hotkey start stop recording keyboard`,
    shortcut: true,
  },
  "participants-from-contacts": {
    tab: "meetings",
    title: msg`Suggest participants from Contacts`,
    keywords: msg`contacts address book participants people macos`,
  },
  "meeting-silence-stop": {
    tab: "meetings",
    title: msg`Stop after silence`,
    keywords: msg`forgotten silence stop recording automatic quiet`,
  },
  "meeting-max-duration": {
    tab: "meetings",
    title: msg`Stop after`,
    keywords: msg`maximum length duration limit hours stop recording`,
  },
  "live-chapters": {
    tab: "meetings",
    title: msg`Live chapters`,
    keywords: msg`chapters topics sections`,
  },
  "floating-bar": {
    tab: "meetings",
    title: msg`Show floating bar`,
    keywords: msg`floating bar widget controls`,
  },
  "meeting-pause-media": {
    tab: "meetings",
    title: msg`Pause media while recording`,
    keywords: msg`music spotify pause media playback`,
  },
  "meeting-exclude-dictation": {
    tab: "meetings",
    title: msg`Leave dictation out of the meeting`,
    keywords: msg`dictation microphone transcript exclude`,
  },
  "meeting-word-radar": {
    tab: "meetings",
    title: msg`Word radar`,
    keywords: msg`alert watch words name mention keyword notify said`,
  },
  "meeting-app-log": {
    tab: "meetings",
    title: msg`Log apps used during meetings`,
    keywords: msg`app window log activity front focus history`,
  },
  "meeting-audio-source": {
    tab: "meetings",
    title: msg`Meeting audio`,
    keywords: msg`system audio app output device source speaker record only one app`,
  },
  "macos-system-audio": {
    tab: "meetings",
    title: msg`System audio capture`,
    keywords: msg`ScreenCaptureKit Core Audio mute silent system sound mac`,
  },
  "meeting-speaker-names": {
    tab: "meetings",
    title: msg`Name speakers from the call app`,
    keywords: msg`speaker names who is speaking slack huddle google meet zoom participants`,
  },
  "browser-extension": {
    tab: "meetings",
    title: msg`Browser extension`,
    keywords: msg`chrome firefox edge brave google meet extension record tab`,
  },
  "browser-extension-camera": {
    tab: "meetings",
    title: msg`Camera in Google Meet`,
    keywords: msg`webcam camera meet browser extension`,
  },
  "meeting-live-diarization": {
    tab: "meetings",
    title: msg`Separate voices live (experimental)`,
    keywords: msg`diarization speakers voices live labels who is speaking`,
  },
  "microphone-priority": {
    tab: "meetings",
    title: msg`Microphone order`,
    keywords: msg`microphone priority preferred order headset fallback`,
  },
  "sound-check": {
    tab: "meetings",
    title: msg`Sound check`,
    keywords: msg`test microphone system audio echo headphones`,
  },
  "separate-speakers": {
    tab: "meetings",
    title: msg`Separate speakers after meetings`,
    keywords: msg`diarization speakers who said`,
  },
  "remember-speakers": {
    tab: "meetings",
    title: msg`Remember speakers`,
    keywords: msg`voice print speakers names`,
  },
  "audio-retention": {
    tab: "meetings",
    title: msg`Audio file retention`,
    keywords: msg`recordings delete storage keep`,
  },
  "transcript-retention": {
    tab: "meetings",
    title: msg`Transcript retention`,
    keywords: msg`transcript delete keep privacy days`,
  },
  "profile-role": {
    tab: "assistant",
    title: msg`Your role`,
    keywords: msg`profile job title about me summaries chat`,
  },
  "about-me": {
    tab: "assistant",
    title: msg`About me`,
    keywords: msg`profile personal context summaries chat`,
  },
  "saved-prompts": {
    tab: "assistant",
    title: msg`Saved prompts`,
    keywords: msg`slash commands chat templates shortcuts`,
  },
  "voice-chat-shortcut": {
    tab: "assistant",
    title: msg`Voice chat`,
    keywords: msg`talk speak voice conversation hands-free read aloud answers shortcut`,
  },
  "mcp-servers": {
    tab: "assistant",
    title: msg`MCP servers`,
    keywords: msg`mcp tools servers codex claude code integrations external chat`,
  },
  "chat-skills": {
    tab: "assistant",
    title: msg`Skills`,
    keywords: msg`skills skill.md instructions workflows chat assistant upload`,
  },
  "semantic-search": {
    tab: "assistant",
    title: msg`Search by meaning`,
    keywords: msg`semantic search embeddings find meetings meaning similar`,
  },
  "enable-annotate": {
    tab: "annotate",
    title: msg`Enable Annotate`,
    keywords: msg`annotate screen ink draw`,
  },
  "enable-replay": {
    tab: "annotate",
    title: msg`Keep the last 15 seconds of the screen`,
    keywords: msg`replay instant clip buffer save what just happened`,
  },
  "replay-shortcut": {
    tab: "annotate",
    title: msg`Save replay shortcut`,
    keywords: msg`replay last seconds clip shortcut`,
    shortcut: true,
  },
  "enable-screen-memory": {
    tab: "screen-memory",
    title: msg`Remember what was on screen`,
    keywords: msg`screen memory history recall search ocr rewind`,
  },
  "screen-memory-shortcut": {
    tab: "screen-memory",
    title: msg`Pause screen memory shortcut`,
    keywords: msg`screen memory pause resume shortcut`,
    shortcut: true,
  },
  "screen-memory-any-browser": {
    tab: "screen-memory",
    title: msg`Browsers that hide which windows are private`,
    keywords: msg`safari chrome private incognito window screen memory`,
  },
  "screen-memory-keep-days": {
    tab: "screen-memory",
    title: msg`Keep screen memory for`,
    keywords: msg`screen memory delete days retention`,
  },
  "screen-memory-max-size": {
    tab: "screen-memory",
    title: msg`Use at most`,
    keywords: msg`screen memory disk space size gigabytes`,
  },
  "screen-memory-daily-recap": {
    tab: "screen-memory",
    title: msg`Write a recap every day`,
    keywords: msg`screen memory daily recap summary yesterday`,
  },
  "enable-screenshots": {
    tab: "capture",
    title: msg`Enable screenshots and recordings`,
    keywords: msg`screenshot screen recording capture`,
  },
  "privacy-mode": {
    tab: "privacy",
    title: msg`Privacy Mode`,
    keywords: msg`privacy pause history capture incognito private`,
  },
  "lock-app": {
    tab: "privacy",
    title: msg`Lock app`,
    keywords: msg`password lock touch id privacy`,
  },
  "hide-windows-from-screen-share": {
    tab: "privacy",
    title: msg`Hide windows from screen sharing`,
    keywords: msg`screen share recording zoom meet hide invisible privacy`,
  },
  "hide-private-cards": {
    tab: "privacy",
    title: msg`Cards and bank accounts`,
    keywords: msg`credit card iban redact hide private data provider`,
  },
  "hide-private-documents": {
    tab: "privacy",
    title: msg`Personal documents`,
    keywords: msg`cpf cnpj rg passport ssn redact hide private data provider`,
  },
  "hide-private-secrets": {
    tab: "privacy",
    title: msg`Passwords and keys`,
    keywords: msg`password api key token pin redact hide private data provider`,
  },
  "hide-private-emails": {
    tab: "privacy",
    title: msg`Email addresses`,
    keywords: msg`email redact hide private data provider`,
  },
  "hide-private-phones": {
    tab: "privacy",
    title: msg`Phone numbers`,
    keywords: msg`phone redact hide private data provider`,
  },
  "command-palette-shortcut": {
    tab: "app",
    title: msg`Command palette shortcut`,
    keywords: msg`command palette actions keyboard shortcut hotkey`,
    shortcut: true,
  },
  "dictation-shortcuts": {
    tab: "dictation",
    title: msg`Dictation shortcuts`,
    keywords: msg`dictation shortcut hotkey key start push to talk`,
    shortcut: true,
  },
  "cancel-shortcut": {
    tab: "dictation",
    title: msg`Cancel shortcut`,
    keywords: msg`cancel dictation escape shortcut`,
    shortcut: true,
  },
  "raw-dictation-shortcut": {
    tab: "dictation",
    title: msg`Dictate without processing`,
    keywords: msg`raw as heard shortcut`,
    shortcut: true,
  },
  "cleanup-dictation-shortcut": {
    tab: "dictation",
    title: msg`Dictate with AI cleanup`,
    keywords: msg`cleanup AI shortcut`,
    shortcut: true,
  },
  "memo-shortcut": {
    tab: "dictation",
    title: msg`Voice memo`,
    keywords: msg`memo note dictation shortcut`,
    shortcut: true,
  },
  "typed-text-shortcut": {
    tab: "dictation",
    title: msg`Clean up typed text shortcut`,
    keywords: msg`typed text cleanup rewrite shortcut`,
    shortcut: true,
  },
  "annotate-ink-color": {
    tab: "annotate",
    title: msg`Ink color`,
    keywords: msg`annotate ink pen draw color red yellow`,
  },
  "annotate-clicks": {
    tab: "annotate",
    title: msg`Mark clicks`,
    keywords: msg`annotate click mouse button record`,
  },
  "annotate-pointing": {
    tab: "annotate",
    title: msg`Hold Control to point`,
    keywords: msg`annotate point pointer halo control`,
  },
  "annotate-shortcut": {
    tab: "annotate",
    title: msg`Annotate shortcut`,
    keywords: msg`annotate record draw shortcut`,
    shortcut: true,
  },
  "annotate-paste-shortcut": {
    tab: "annotate",
    title: msg`Paste last annotation shortcut`,
    keywords: msg`annotate paste shortcut`,
    shortcut: true,
  },
  "annotate-pen-shortcut": {
    tab: "annotate",
    title: msg`Pen shortcut`,
    keywords: msg`annotate pen draw shortcut`,
    shortcut: true,
  },
  "capture-area-shortcut": {
    tab: "capture",
    title: msg`Capture area`,
    keywords: msg`screenshot area shortcut`,
    shortcut: true,
  },
  "capture-fullscreen-shortcut": {
    tab: "capture",
    title: msg`Capture full screen`,
    keywords: msg`screenshot full screen shortcut`,
    shortcut: true,
  },
  "capture-window-shortcut": {
    tab: "capture",
    title: msg`Capture window`,
    keywords: msg`screenshot window shortcut`,
    shortcut: true,
  },
  "capture-record-shortcut": {
    tab: "capture",
    title: msg`Record screen`,
    keywords: msg`screen recording movie shortcut`,
    shortcut: true,
  },
  "capture-gif-shortcut": {
    tab: "capture",
    title: msg`Record GIF`,
    keywords: msg`gif animation recording shortcut`,
    shortcut: true,
  },
} satisfies Record<
  string,
  {
    tab: SettingsTab;
    title: MessageDescriptor;
    keywords: MessageDescriptor;
    /**
     * The row records a keyboard shortcut: the command palette offers to
     * change it, opening the row with its recorder.
     */
    shortcut?: true;
  }
>;

export type SettingId = keyof typeof SETTINGS_INDEX;

const fold = (value: string) =>
  value
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/**
 * The settings whose title or keywords hold every word of
 * `query`, in any case and with or without accents, best matches first:
 * those whose title holds the query. `translate` gives each message in the
 * app's language, and `pageLabel` is undefined for a page this build hides.
 */
export function searchSettings(
  query: string,
  translate: (message: MessageDescriptor) => string,
  pageLabel: (tab: SettingsTab) => string | undefined,
) {
  const words = fold(query).split(/\s+/u).filter(Boolean);
  if (words.length === 0) return [];
  return Object.entries(SETTINGS_INDEX)
    .flatMap(([id, entry]) => {
      const page = pageLabel(entry.tab);
      if (page === undefined) return [];
      const title = translate(entry.title);
      const haystack = fold(`${title} ${translate(entry.keywords)}`);
      if (!words.every((word) => haystack.includes(word))) return [];
      const rank = fold(title).includes(words.join(" ")) ? 0 : 1;
      return [{ id: id as SettingId, tab: entry.tab, title, page, rank }];
    })
    .sort((a, b) => a.rank - b.rank);
}

/**
 * Every shortcut setting on a page this build shows, by its row's title,
 * for the command palette's "Change shortcut" actions.
 */
export function shortcutSettings(
  translate: (message: MessageDescriptor) => string,
  pageLabel: (tab: SettingsTab) => string | undefined,
) {
  return Object.entries(SETTINGS_INDEX).flatMap(([id, entry]) => {
    if (!("shortcut" in entry)) return [];
    const page = pageLabel(entry.tab);
    if (page === undefined) return [];
    return [
      {
        id: id as SettingId,
        tab: entry.tab,
        title: translate(entry.title),
        keywords: translate(entry.keywords),
        page,
      },
    ];
  });
}
