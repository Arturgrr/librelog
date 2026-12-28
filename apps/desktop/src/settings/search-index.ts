import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import { availableShortcuts } from "~/shortcuts/registry";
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
  "home-screen": {
    tab: "app",
    title: msg`Home screen`,
    keywords: msg`start first tasks notes last screen open launch`,
  },
  "whats-new": {
    tab: "app",
    title: msg`What's new`,
    keywords: msg`release notes changelog version`,
  },
  "suggest-tags": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Suggest tags for each note`,
    keywords: msg`tag tags label organize ai`,
  },
  "suggest-new-tags": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Suggest new tags too`,
    keywords: msg`tag create`,
  },
  "accept-suggested-tags": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Add suggested tags by itself`,
    keywords: msg`tag automatic accept`,
  },
  "tasks-inherit-tags": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Tasks take the tags of their note`,
    keywords: msg`tag inherit task`,
  },
  "tag-captures-and-dictations": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Tags on captures and dictations`,
    keywords: msg`tag screenshot dictation`,
  },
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
  "restart-to-update": {
    tab: "app",
    title: msg`Restart by itself to update`,
    keywords: msg`update restart relaunch automatic countdown`,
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
  "setup-checklist": {
    tab: "app",
    title: msg`Show what's left on the home screen`,
    keywords: msg`setup checklist configure missing start guide`,
  },
  "set-up-again": {
    tab: "app",
    title: msg`First setup`,
    keywords: msg`onboarding welcome start again redo restart setup permissions tutorial`,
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
    section: "general",
    title: msg`Enable dictation`,
    keywords: msg`dictation voice typing speech`,
  },
  "keep-microphone-ready": {
    tab: "dictation",
    section: "sound",
    title: msg`Keep microphone ready`,
    keywords: msg`microphone warm open latency`,
  },
  "keep-microphone-open": {
    tab: "dictation",
    section: "sound",
    title: msg`Keep microphone open after dictating`,
    keywords: msg`microphone open latency quick next dictation`,
  },
  "voice-isolation": {
    tab: "dictation",
    section: "sound",
    title: msg`Voice isolation`,
    keywords: msg`noise background voice processing mic mode`,
  },
  "noise-reduction": {
    tab: "dictation",
    section: "sound",
    title: msg`Noise reduction`,
    keywords: msg`noise background fan hum denoise suppression`,
  },
  "own-voice-only": {
    tab: "dictation",
    section: "sound",
    title: msg`Keep only my voice (experimental)`,
    keywords: msg`own voice other people background speakers voiceprint isolate`,
  },
  "language-suggestions": {
    tab: "dictation",
    section: "general",
    title: msg`Suggest another language`,
    keywords: msg`language switch detect spoken another`,
  },
  "mute-shortcut": {
    tab: "shortcuts",
    title: msg`Hold to mute`,
    keywords: msg`mute microphone hold space key shortcut`,
    shortcut: true,
  },
  "avoid-bluetooth-microphone": {
    tab: "dictation",
    section: "sound",
    title: msg`Avoid Bluetooth headset microphone`,
    keywords: msg`bluetooth headset airpods microphone`,
  },
  "clamshell-microphone": {
    tab: "dictation",
    section: "sound",
    title: msg`Microphone with the lid closed`,
    keywords: msg`clamshell lid closed laptop external display monitor microphone`,
  },
  "microphone-input-channel": {
    tab: "dictation",
    section: "sound",
    title: msg`Input channel`,
    keywords: msg`audio interface input channel mono stereo multichannel`,
  },
  "live-preview": {
    tab: "dictation",
    section: "general",
    title: msg`Live transcript preview`,
    keywords: msg`live words streaming preview`,
  },
  "live-typing": {
    tab: "dictation",
    section: "general",
    title: msg`Type live into the field`,
    keywords: msg`live typing type as you speak wayland x11 linux gtk google docs word`,
  },
  "live-typing-canvas": {
    tab: "dictation",
    section: "general",
    title: msg`Type live into web documents`,
    keywords: msg`live typing type as you speak canvas browser google docs word zoho onlyoffice mac`,
  },
  "faster-live-text": {
    tab: "dictation",
    section: "general",
    title: msg`Faster live text`,
    keywords: msg`live words latency delay preview speed`,
  },
  "dictation-sounds": {
    tab: "dictation",
    section: "sound",
    title: msg`Dictation sounds`,
    keywords: msg`sounds beep cue volume`,
  },
  "voice-filter": {
    tab: "dictation",
    section: "sound",
    title: msg`Voice filter for calls (experimental)`,
    keywords: msg`voice filter virtual microphone call muffle mute robot dictating`,
  },
  "virtual-microphone": {
    tab: "dictation",
    section: "sound",
    title: msg`Librelog Microphone`,
    keywords: msg`virtual microphone driver install remove call app`,
  },
  "voice-filter-mode": {
    tab: "dictation",
    section: "sound",
    title: msg`Filter`,
    keywords: msg`voice filter mode muffled quiet muted robot preview`,
  },
  "dictation-sound-output": {
    tab: "dictation",
    section: "sound",
    title: msg`Play sounds on`,
    keywords: msg`sound output device speaker headphones`,
  },
  "dictation-indicator": {
    tab: "dictation",
    section: "sound",
    title: msg`Dictation indicator`,
    keywords: msg`indicator overlay hud notch`,
  },
  "indicator-follows-pointer": {
    tab: "dictation",
    section: "sound",
    title: msg`Indicator follows the pointer`,
    keywords: msg`indicator hud mouse cursor pointer monitor display`,
  },
  "indicator-height": {
    tab: "dictation",
    section: "sound",
    title: msg`Indicator height`,
    keywords: msg`indicator hud dock taskbar bottom gap offset`,
  },
  "dictation-hud-size": {
    tab: "dictation",
    section: "sound",
    title: msg`Indicator size`,
    keywords: msg`indicator hud size bigger smaller scale`,
  },
  "dictation-hud-opacity": {
    tab: "dictation",
    section: "sound",
    title: msg`Indicator opacity`,
    keywords: msg`indicator hud opacity transparency transparent`,
  },
  "dictation-hud-color": {
    tab: "dictation",
    section: "sound",
    title: msg`Indicator color`,
    keywords: msg`indicator hud color colour accent`,
  },
  "dictation-hud-still": {
    tab: "dictation",
    section: "sound",
    title: msg`Still indicator`,
    keywords: msg`indicator hud animation motion still reduce`,
  },
  "while-dictating": {
    tab: "dictation",
    section: "sound",
    title: msg`While dictating`,
    keywords: msg`pause mute lower music media`,
  },
  "dictation-output": {
    tab: "dictation",
    section: "text",
    title: msg`Output`,
    keywords: msg`paste type insert clipboard copy`,
  },
  "dictation-output-file": {
    tab: "dictation",
    section: "text",
    title: msg`Dictation file`,
    keywords: msg`file append log notes txt markdown output`,
  },
  "return-to-app": {
    tab: "dictation",
    section: "text",
    title: msg`Return to the app you started in`,
    keywords: msg`focus switch app paste`,
  },
  "paste-last-shortcut": {
    tab: "shortcuts",
    title: msg`Paste last dictation`,
    keywords: msg`paste again repeat shortcut`,
    shortcut: true,
  },
  "paste-raw-shortcut": {
    tab: "shortcuts",
    title: msg`Paste last dictation as heard`,
    keywords: msg`paste raw original unprocessed shortcut`,
    shortcut: true,
  },
  "repeat-dictation-shortcut": {
    tab: "shortcuts",
    title: msg`Repeat last dictation`,
    keywords: msg`repeat again reprocess redo shortcut`,
    shortcut: true,
  },
  "scratchpad-shortcut": {
    tab: "shortcuts",
    title: msg`Scratchpad`,
    keywords: msg`floating notes window quick note always on top shortcut tabs`,
    shortcut: true,
  },
  "coding-task-shortcut": {
    tab: "shortcuts",
    title: msg`Speak a task`,
    keywords: msg`coding agent claude code codex opencode voice terminal shortcut`,
    shortcut: true,
  },
  "mcp-http": {
    tab: "integrations",
    title: msg`Serve MCP on this computer`,
    keywords: msg`mcp http agent url token server port`,
  },
  "undo-dictation-shortcut": {
    tab: "shortcuts",
    title: msg`Undo last dictation`,
    keywords: msg`undo erase remove delete last dictation shortcut`,
    shortcut: true,
  },
  "keep-last-on-clipboard": {
    tab: "dictation",
    section: "text",
    title: msg`Keep last dictation on the clipboard`,
    keywords: msg`clipboard copy`,
  },
  "add-copied-text": {
    tab: "dictation",
    section: "text",
    title: msg`Add text copied while dictating`,
    keywords: msg`clipboard copy link paste append`,
  },
  "switch-preset-shortcut": {
    tab: "shortcuts",
    title: msg`Switch preset`,
    keywords: msg`preset model language switch`,
    shortcut: true,
  },
  "switch-with-keyboard-layout": {
    tab: "dictation",
    section: "modes",
    title: msg`Switch with keyboard layout`,
    keywords: msg`keyboard layout input source language`,
  },
  "send-after-pasting": {
    tab: "dictation",
    section: "text",
    title: msg`Send after pasting`,
    keywords: msg`enter return submit send`,
  },
  "send-key": {
    tab: "dictation",
    section: "text",
    title: msg`Key that sends`,
    keywords: msg`send enter return ctrl command cmd chat`,
  },
  "insert-method": {
    tab: "dictation",
    section: "text",
    title: msg`Insert text by`,
    keywords: msg`paste type clipboard control shift insert remote desktop keys method`,
  },
  "type-in-terminals": {
    tab: "dictation",
    section: "text",
    title: msg`Type into terminals`,
    keywords: msg`terminal claude code codex agent pasted text lines`,
  },
  "copy-without-field": {
    tab: "dictation",
    section: "text",
    title: msg`Copy when there is no text field`,
    keywords: msg`clipboard copied card no field focus indicator`,
  },
  "shift-enter": {
    tab: "dictation",
    section: "text",
    title: msg`New lines as Shift+Enter`,
    keywords: msg`line break newline paragraph enter chat send`,
  },
  "remove-hesitations": {
    tab: "dictation",
    section: "text",
    title: msg`Remove hesitations`,
    keywords: msg`filler um uh words`,
  },
  "spoken-formatting": {
    tab: "dictation",
    section: "text",
    title: msg`Spoken formatting`,
    keywords: msg`new line paragraph commands`,
  },
  "spoken-symbols": {
    tab: "dictation",
    section: "text",
    title: msg`Spoken symbols`,
    keywords: msg`punctuation symbols comma period`,
  },
  "spoken-emoji": {
    tab: "dictation",
    section: "text",
    title: msg`Spoken emoji`,
    keywords: msg`emoji emoticon smiley thumbs up`,
  },
  "spoken-acronyms": {
    tab: "dictation",
    section: "text",
    title: msg`Spelled acronyms`,
    keywords: msg`acronym letters spell initials abbreviation`,
  },
  "spoken-disfluencies": {
    tab: "dictation",
    section: "text",
    title: msg`Clean up what I say`,
    keywords: msg`disfluencies repetitions false starts corrections stutter cleanup tagger`,
  },
  "symbols-after-a-word": {
    tab: "dictation",
    section: "text",
    title: msg`Symbols after a trigger word`,
    keywords: msg`symbol trigger punctuation code comma colon custom`,
  },
  "code-commands": {
    tab: "dictation",
    section: "text",
    title: msg`Slash commands and file mentions`,
    keywords: msg`slash command mention file code terminal editor agent`,
  },
  paragraphs: {
    tab: "dictation",
    section: "text",
    title: msg`Paragraphs`,
    keywords: msg`paragraph long text blocks line breaks`,
  },
  "skip-ai-for-short-dictations": {
    tab: "dictation",
    section: "ai",
    title: msg`Skip AI for short dictations`,
    keywords: msg`short quick fast instant words cleanup`,
  },
  "audio-model-dictation": {
    tab: "dictation",
    section: "ai",
    title: msg`Transcribe and clean in one step`,
    keywords: msg`multimodal audio model gemini gpt audio one step experimental`,
  },
  "show-what-changed": {
    tab: "dictation",
    section: "ai",
    title: msg`Show what changed`,
    keywords: msg`diff changes edits notification cleanup`,
  },
  "more-context": {
    tab: "dictation",
    section: "ai",
    title: msg`More context for cleanup`,
    keywords: msg`clipboard selection recent dictations context`,
  },
  "writing-style": {
    tab: "dictation",
    section: "text",
    title: msg`Writing style`,
    keywords: msg`style tone casual formal`,
  },
  "chinese-script": {
    tab: "dictation",
    section: "text",
    title: msg`Chinese characters`,
    keywords: msg`chinese simplified traditional mandarin 中文 简体 繁體 convert`,
  },
  "chinese-spacing": {
    tab: "dictation",
    section: "text",
    title: msg`Space Chinese from English`,
    keywords: msg`chinese english mixed spacing pangu`,
  },
  "learn-punctuation": {
    tab: "dictation",
    section: "text",
    title: msg`Learn my punctuation`,
    keywords: msg`punctuation period comma habits corrections learn`,
  },
  "spoken-mode-switch": {
    tab: "dictation",
    section: "modes",
    title: msg`Choose a mode by voice`,
    keywords: msg`mode switch spoken word voice trigger`,
  },
  "voice-commands": {
    tab: "dictation",
    section: "modes",
    title: msg`Voice commands`,
    keywords: msg`command open app scroll go back control computer`,
  },
  "clean-up-with-ai": {
    tab: "dictation",
    section: "ai",
    title: msg`Clean up with AI`,
    keywords: msg`cleanup grammar AI rewrite`,
  },
  "cleanup-prompts": {
    tab: "dictation",
    section: "ai",
    title: msg`Cleanup prompts`,
    keywords: msg`prompt email summarize summary agent rewrite custom`,
  },
  "dictation-scripts": {
    tab: "dictation",
    section: "text",
    title: msg`Scripts`,
    keywords: msg`script typescript javascript code custom transformation`,
  },
  "neutral-voice": {
    tab: "dictation",
    section: "ai",
    title: msg`Neutral voice`,
    keywords: msg`neutral plain anonymous style privacy rewrite local`,
  },
  "rewrite-by-voice": {
    tab: "dictation",
    section: "ai",
    title: msg`Rewrite by voice`,
    keywords: msg`voice command rewrite AI`,
  },
  "answer-panel": {
    tab: "dictation",
    section: "ai",
    title: msg`Answer questions in a panel`,
    keywords: msg`assistant question ask voice floating panel answer experimental`,
  },
  "translate-dictation": {
    tab: "dictation",
    section: "ai",
    title: msg`Translate dictation`,
    keywords: msg`translation language translate output English Portuguese`,
  },
  "edit-selection-by-voice": {
    tab: "dictation",
    section: "ai",
    title: msg`Edit selected text by voice`,
    keywords: msg`selection edit voice AI`,
  },
  "voice-edit-preview": {
    tab: "dictation",
    section: "ai",
    title: msg`Preview edits by voice`,
    keywords: msg`voice edit draft panel confirm insert rewrite selection`,
  },
  "use-screen": {
    tab: "dictation",
    section: "ai",
    title: msg`Use what's on screen`,
    keywords: msg`screen context window names`,
  },
  "read-screen-pictures": {
    tab: "dictation",
    section: "ai",
    title: msg`Read apps that hide their text`,
    keywords: msg`screen ocr picture text recognition context remote desktop`,
  },
  "learn-from-corrections": {
    tab: "dictation",
    section: "ai",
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
    tab: "dictation",
    section: "history",
    title: msg`Keep dictations for`,
    keywords: msg`history retention delete days`,
  },
  "dictation-history-max-count": {
    tab: "dictation",
    section: "history",
    title: msg`Keep at most`,
    keywords: msg`history size limit maximum dictations pin pinned`,
  },
  "keep-audio": {
    tab: "dictation",
    section: "history",
    title: msg`Keep dictation audio`,
    keywords: msg`recording audio wav history`,
  },
  "dictation-audio-retention": {
    tab: "dictation",
    section: "history",
    title: msg`Keep audio for`,
    keywords: msg`audio recording retention delete days storage`,
  },
  "dictation-audio-max-size": {
    tab: "dictation",
    section: "history",
    title: msg`Most audio kept`,
    keywords: msg`audio size limit gb disk storage zip export`,
  },
  autocomplete: {
    tab: "dictation",
    section: "autocomplete",
    title: msg`Autocomplete`,
    keywords: msg`suggest continue sentence text prediction predictive typing any app tab ghost`,
  },
  "autocomplete-shortcut": {
    tab: "shortcuts",
    title: msg`Accept a suggestion`,
    keywords: msg`autocomplete tab key shortcut insert`,
    shortcut: true,
  },
  "autocomplete-window-text": {
    tab: "dictation",
    section: "autocomplete",
    title: msg`Use the window's text`,
    keywords: msg`autocomplete context screen window suggestions`,
  },
  "wake-word": {
    tab: "dictation",
    section: "general",
    title: msg`Wake word`,
    keywords: msg`hey voice activation always listening hands-free phrase start stop`,
  },
  "stop-on-silence": {
    tab: "dictation",
    section: "general",
    title: msg`Stop when you stop talking`,
    keywords: msg`silence quiet pause automatic stop hands-free`,
  },
  "speech-detection-sensitivity": {
    tab: "dictation",
    section: "sound",
    title: msg`Speech detection sensitivity`,
    keywords: msg`vad voice activity detection threshold noise sensitive`,
  },
  "speech-detection-silence": {
    tab: "dictation",
    section: "sound",
    title: msg`Silence that ends speech`,
    keywords: msg`vad pause silence min milliseconds`,
  },
  "send-by-voice": {
    tab: "dictation",
    section: "text",
    title: msg`Send by voice`,
    keywords: msg`send it enter return message phrase`,
  },
  "keep-cancelled-dictations": {
    tab: "dictation",
    section: "history",
    title: msg`Keep cancelled dictations`,
    keywords: msg`cancel recover undo history audio`,
  },
  "history-excluded-apps": {
    tab: "dictation",
    section: "history",
    title: msg`Never save dictations from`,
    keywords: msg`password manager privacy exclude apps history`,
  },
  "always-record-apps": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Always record calls from`,
    keywords: msg`automatic recording start zoom meet teams slack`,
  },
  "forgot-to-record": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Record when you forgot to`,
    keywords: msg`forgot record automatically countdown cancel microphone call`,
  },
  "watched-folder": {
    tab: "notes",
    section: "files",
    title: msg`Transcribe audio from a folder`,
    keywords: msg`watched folder voice memos import automatic phone`,
  },
  "sample-meetings": {
    tab: "notes",
    section: "files",
    title: msg`Sample meetings`,
    keywords: msg`demo example sample meetings try test onboarding`,
  },
  "import-recordings": {
    tab: "notes",
    section: "files",
    title: msg`Import recordings`,
    keywords: msg`import audio video files batch queue url link download transcribe`,
  },
  "import-apps": {
    tab: "notes",
    section: "files",
    title: msg`Import from other apps`,
    keywords: msg`import granola otter fireflies notion macwhisper word pdf docx html json txt markdown subtitles migrate transcripts`,
  },
  "import-apple-notes": {
    tab: "notes",
    section: "files",
    title: msg`Apple Notes`,
    keywords: msg`import notes mac migrate`,
  },
  "import-dictations": {
    tab: "notes",
    section: "files",
    title: msg`Dictations from other apps`,
    keywords: msg`import wispr flow superwhisper voiceink handy openwhispr history csv migrate`,
  },
  "import-vocabulary": {
    tab: "notes",
    section: "files",
    title: msg`Words and replacements from other apps`,
    keywords: msg`import vocabulary dictionary snippets wispr flow superwhisper voiceink handy openwhispr migrate`,
  },
  "import-text-replacements": {
    tab: "notes",
    section: "files",
    title: msg`Text replacements from macOS`,
    keywords: msg`import keyboard shortcuts snippets dictionary migrate`,
  },
  "stop-when-meeting-ends": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Stop when meeting ends`,
    keywords: msg`stop recording call ends automatic`,
  },
  "capture-shared-screens": {
    tab: "notes",
    section: "recording",
    title: msg`Capture shared screens in Memos`,
    keywords: msg`screen share screenshot slides`,
  },
  "describe-shared-screens": {
    tab: "notes",
    section: "recording",
    title: msg`Describe shared screens`,
    keywords: msg`screen share vision model description image slides`,
  },
  "meeting-screen-video": {
    tab: "notes",
    section: "recording",
    title: msg`Record the screen in meetings`,
    keywords: msg`screen video recording meeting record display note experimental`,
  },
  "auto-summary": {
    tab: "notes",
    section: "models",
    title: msg`Summarize automatically`,
    keywords: msg`summary automatic generate meeting ends`,
  },
  "auto-model-per-language": {
    tab: "transcription",
    title: msg`Best model for each language`,
    keywords: msg`automatic local speech model language pick choose`,
  },
  "summary-fallback-model": {
    tab: "notes",
    section: "models",
    title: msg`Fallback summary model`,
    keywords: msg`backup second model summary title fails error retry`,
  },
  "suggest-folder": {
    tab: "notes",
    section: "folders-and-tags",
    title: msg`Suggest a folder`,
    keywords: msg`folder file organize summary AI move`,
  },
  "meeting-shortcut": {
    tab: "shortcuts",
    title: msg`Meeting shortcut`,
    keywords: msg`shortcut hotkey start stop recording keyboard`,
    shortcut: true,
  },
  "participants-from-contacts": {
    tab: "notes",
    section: "voices",
    title: msg`Suggest participants from Contacts`,
    keywords: msg`contacts address book participants people macos`,
  },
  "meeting-silence-stop": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Stop after silence`,
    keywords: msg`forgotten silence stop recording automatic quiet`,
  },
  "meeting-max-duration": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Stop after`,
    keywords: msg`maximum length duration limit hours stop recording`,
  },
  "note-full-width": {
    tab: "notes",
    section: "models",
    title: msg`Full-width notes`,
    keywords: msg`wide reading width centered column text margins`,
  },
  "live-chapters": {
    tab: "notes",
    section: "models",
    title: msg`Live chapters`,
    keywords: msg`chapters topics sections`,
  },
  "floating-bar": {
    tab: "notes",
    section: "recording",
    title: msg`Show floating bar`,
    keywords: msg`floating bar widget controls`,
  },
  "meeting-pause-media": {
    tab: "notes",
    section: "recording",
    title: msg`Pause media while recording`,
    keywords: msg`music spotify pause media playback`,
  },
  "meeting-exclude-dictation": {
    tab: "notes",
    section: "recording",
    title: msg`Leave dictation out of the meeting`,
    keywords: msg`dictation microphone transcript exclude`,
  },
  "meeting-noise-cleanup": {
    tab: "notes",
    section: "recording",
    title: msg`Reduce noise before transcribing`,
    keywords: msg`noise reduction denoise fan hum background transcription`,
  },
  "meeting-own-voice-only": {
    tab: "notes",
    section: "recording",
    title: msg`Keep only my voice on the microphone (experimental)`,
    keywords: msg`own voice other people background speakers voiceprint isolate`,
  },
  "meeting-word-radar": {
    tab: "notes",
    section: "recording",
    title: msg`Word radar`,
    keywords: msg`alert watch words name mention keyword notify said`,
  },
  "meeting-app-log": {
    tab: "notes",
    section: "recording",
    title: msg`Log apps used during meetings`,
    keywords: msg`app window log activity front focus history`,
  },
  "meeting-audio-source": {
    tab: "notes",
    section: "recording",
    title: msg`Meeting audio`,
    keywords: msg`system audio app output device source speaker record only one app`,
  },
  "macos-system-audio": {
    tab: "notes",
    section: "recording",
    title: msg`System audio capture`,
    keywords: msg`ScreenCaptureKit Core Audio mute silent system sound mac`,
  },
  "meeting-speaker-names": {
    tab: "notes",
    section: "voices",
    title: msg`Name speakers from the call app`,
    keywords: msg`speaker names who is speaking slack huddle google meet zoom participants`,
  },
  "browser-extension": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Browser extension`,
    keywords: msg`chrome firefox edge brave google meet extension record tab`,
  },
  "browser-extension-camera": {
    tab: "notes",
    section: "start-and-stop",
    title: msg`Camera in Google Meet`,
    keywords: msg`webcam camera meet browser extension`,
  },
  "meeting-live-diarization": {
    tab: "notes",
    section: "voices",
    title: msg`Separate voices live (experimental)`,
    keywords: msg`diarization speakers voices live labels who is speaking`,
  },
  "microphone-priority": {
    tab: "notes",
    section: "recording",
    title: msg`Microphone order`,
    keywords: msg`microphone priority preferred order headset fallback`,
  },
  "sound-check": {
    tab: "notes",
    section: "recording",
    title: msg`Sound check`,
    keywords: msg`test microphone system audio echo headphones`,
  },
  "separate-speakers": {
    tab: "notes",
    section: "voices",
    title: msg`Separate speakers after meetings`,
    keywords: msg`diarization speakers who said`,
  },
  "remember-speakers": {
    tab: "notes",
    section: "voices",
    title: msg`Remember speakers`,
    keywords: msg`voice print speakers names`,
  },
  "audio-retention": {
    tab: "notes",
    section: "files",
    title: msg`Audio file retention`,
    keywords: msg`recordings delete storage keep`,
  },
  "transcript-retention": {
    tab: "notes",
    section: "files",
    title: msg`Transcript retention`,
    keywords: msg`transcript delete keep privacy days`,
  },
  "chat-review-summary-edits": {
    tab: "assistant",
    title: msg`Review changes first`,
    keywords: msg`chat edit summary diff accept apply undo highlight`,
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
    tab: "shortcuts",
    title: msg`Voice chat shortcut`,
    keywords: msg`talk speak voice conversation hands-free read aloud answers shortcut`,
    shortcut: true,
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
    tab: "other-models",
    title: msg`Search by meaning`,
    keywords: msg`semantic search embeddings find meetings meaning similar`,
  },
  "enable-annotate": {
    tab: "annotate",
    title: msg`Enable Show`,
    keywords: msg`show annotate screen ink draw`,
  },
  "enable-replay": {
    tab: "capture",
    section: "replay",
    title: msg`Keep the last 15 seconds of the screen`,
    keywords: msg`replay instant clip buffer save what just happened`,
  },
  "replay-shortcut": {
    tab: "shortcuts",
    title: msg`Save replay shortcut`,
    keywords: msg`replay last seconds clip shortcut`,
    shortcut: true,
  },
  "enable-screen-memory": {
    tab: "capture",
    section: "memory",
    title: msg`Remember what was on screen`,
    keywords: msg`screen memory history recall search ocr rewind`,
  },
  "screen-memory-shortcut": {
    tab: "shortcuts",
    title: msg`Pause screen memory shortcut`,
    keywords: msg`screen memory pause resume shortcut`,
    shortcut: true,
  },
  "screen-memory-any-browser": {
    tab: "capture",
    section: "memory",
    title: msg`Browsers that hide which windows are private`,
    keywords: msg`safari chrome private incognito window screen memory`,
  },
  "screen-memory-keep-days": {
    tab: "capture",
    section: "memory",
    title: msg`Keep screen memory for`,
    keywords: msg`screen memory delete days retention`,
  },
  "screen-memory-max-size": {
    tab: "capture",
    section: "memory",
    title: msg`Use at most`,
    keywords: msg`screen memory disk space size gigabytes`,
  },
  "screen-memory-daily-recap": {
    tab: "capture",
    section: "memory",
    title: msg`Write a recap every day`,
    keywords: msg`screen memory daily recap summary yesterday`,
  },
  "enable-screenshots": {
    tab: "capture",
    section: "general",
    title: msg`Enable screenshots and recordings`,
    keywords: msg`screenshot screen recording capture`,
  },
  "capture-close-after-copy": {
    tab: "capture",
    section: "general",
    title: msg`Close the editor after copying`,
    keywords: msg`screenshot editor copy clipboard close card`,
  },
  "capture-record-keys": {
    tab: "capture",
    section: "recordings",
    title: msg`Keep the shortcuts I use`,
    keywords: msg`recording video keystrokes keys pressed show shortcuts clicks`,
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
    tab: "shortcuts",
    title: msg`Command palette shortcut`,
    keywords: msg`command palette actions keyboard shortcut hotkey`,
    shortcut: true,
  },
  "dictation-shortcuts": {
    tab: "shortcuts",
    title: msg`Dictation shortcuts`,
    keywords: msg`dictation shortcut hotkey key start push to talk`,
    shortcut: true,
  },
  "cancel-shortcut": {
    tab: "shortcuts",
    title: msg`Cancel shortcut`,
    keywords: msg`cancel dictation escape shortcut`,
    shortcut: true,
  },
  "raw-dictation-shortcut": {
    tab: "shortcuts",
    title: msg`Dictate without processing`,
    keywords: msg`raw as heard shortcut`,
    shortcut: true,
  },
  "cleanup-dictation-shortcut": {
    tab: "shortcuts",
    title: msg`Dictate with AI cleanup`,
    keywords: msg`cleanup AI shortcut`,
    shortcut: true,
  },
  "memo-shortcut": {
    tab: "shortcuts",
    title: msg`Voice memo`,
    keywords: msg`memo note dictation shortcut`,
    shortcut: true,
  },
  "typed-text-shortcut": {
    tab: "shortcuts",
    title: msg`Clean up typed text`,
    keywords: msg`typed text cleanup rewrite shortcut`,
    shortcut: true,
  },
  "annotate-ink-color": {
    tab: "annotate",
    title: msg`Ink color`,
    keywords: msg`show annotate ink pen draw color red yellow`,
  },
  "annotate-clicks": {
    tab: "annotate",
    title: msg`Mark clicks`,
    keywords: msg`show annotate click mouse button record`,
  },
  "annotate-pointing": {
    tab: "annotate",
    title: msg`Hold Control to point`,
    keywords: msg`show annotate point pointer halo control`,
  },
  "annotate-shortcut": {
    tab: "shortcuts",
    title: msg`Show shortcut`,
    keywords: msg`show annotate record draw shortcut`,
    shortcut: true,
  },
  "annotate-paste-shortcut": {
    tab: "shortcuts",
    title: msg`Paste last annotation shortcut`,
    keywords: msg`show annotate paste shortcut`,
    shortcut: true,
  },
  "annotate-pen-shortcut": {
    tab: "shortcuts",
    title: msg`Pen shortcut`,
    keywords: msg`show annotate pen draw shortcut`,
    shortcut: true,
  },
  "capture-area-shortcut": {
    tab: "shortcuts",
    title: msg`Capture area`,
    keywords: msg`screenshot area shortcut`,
    shortcut: true,
  },
  "capture-fullscreen-shortcut": {
    tab: "shortcuts",
    title: msg`Capture full screen`,
    keywords: msg`screenshot full screen shortcut`,
    shortcut: true,
  },
  "capture-window-shortcut": {
    tab: "shortcuts",
    title: msg`Capture window`,
    keywords: msg`screenshot window shortcut`,
    shortcut: true,
  },
  "capture-record-shortcut": {
    tab: "shortcuts",
    title: msg`Record screen`,
    keywords: msg`screen recording movie shortcut`,
    shortcut: true,
  },
  "capture-gif-shortcut": {
    tab: "shortcuts",
    title: msg`Record GIF`,
    keywords: msg`gif animation recording shortcut`,
    shortcut: true,
  },
  "capture-draw-shortcut": {
    tab: "shortcuts",
    title: msg`Draw while recording`,
    keywords: msg`draw pen ink annotate screen recording shift shortcut`,
    shortcut: true,
  },
} satisfies Record<
  string,
  {
    tab: SettingsTab;
    /** The part of the page that has the row, on a page with several. */
    section?: string;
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

export function settingPlace(id: SettingId): {
  tab: SettingsTab;
  section?: string;
} {
  return SETTINGS_INDEX[id];
}

/** Shortcuts of what this computer doesn't have are on no page. */
function hiddenShortcuts() {
  const shown = new Set<string>(availableShortcuts().map(({ id }) => id));
  return (id: string, entry: object) => "shortcut" in entry && !shown.has(id);
}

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
  const hidden = hiddenShortcuts();
  return Object.entries(SETTINGS_INDEX)
    .flatMap(([id, entry]) => {
      const page = pageLabel(entry.tab);
      if (page === undefined || hidden(id, entry)) return [];
      const title = translate(entry.title);
      const haystack = fold(`${title} ${translate(entry.keywords)}`);
      if (!words.every((word) => haystack.includes(word))) return [];
      const rank = fold(title).includes(words.join(" ")) ? 0 : 1;
      return [
        {
          ...settingPlace(id as SettingId),
          id: id as SettingId,
          title,
          page,
          rank,
        },
      ];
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
  const hidden = hiddenShortcuts();
  return Object.entries(SETTINGS_INDEX).flatMap(([id, entry]) => {
    if (!("shortcut" in entry) || hidden(id, entry)) return [];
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
