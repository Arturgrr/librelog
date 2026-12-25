# CLI commands

Use `--json` for agent-readable output.

Linux Flatpak installs this command as `librelog-cli`; use that name instead of `librelog` in the examples when that is the command on PATH.

```bash
librelog --json doctor
librelog --json meetings list --query "planning" --limit 20 --offset 0
librelog --json meetings search "pricing timeline" --person maria --from 2026-01-01 --to 2026-03-31
librelog --json meetings search "when did we agree to delay the launch" --meaning --limit 5
librelog --json meetings folders --query "clients"
librelog --json meetings list --folder "Clients/ACME" --limit 20
librelog --json meetings get MEETING_ID
librelog --json meetings note MEETING_ID --kind note
librelog --json meetings note MEETING_ID --kind summary
librelog --json meetings history MEETING_ID --limit 20 --offset 0
librelog --json proposals list --meeting MEETING_ID
librelog --json proposals create --meeting MEETING_ID --kind summary --content "Replacement markdown"
librelog --json proposals show PROPOSAL_ID
librelog --json proposals decline PROPOSAL_ID
librelog --json speakers list --meeting MEETING_ID
librelog --json speakers name 2 "Ana Lima" --meeting MEETING_ID --propose
librelog --json speakers confirm 2 --meeting MEETING_ID
librelog --json speakers discard 2 --meeting MEETING_ID
```

`speakers name --propose` saves a guess the user confirms or discards; propose rather than name a speaker unless the user says who it is. Speaker numbers change after a change, so list them again.

`proposals create` stages a pending edit. Do not claim the meeting changed. A human applies or declines it in the Librelog desktop app.

Meeting commands read the local database. Meetings include `folder_path`, or `null` outside a folder.

`meetings search` finds meetings whose title, memo, summaries, transcript or people contain every word of the query, optionally narrowed by `--person` (participant or speaker name or email), `--from` and `--to` (`YYYY-MM-DD`, UTC; `--to` includes the whole day) and `--folder`. Each result adds `matched_in` and an `excerpt`. Use it when the user remembers what was said, who was there, or roughly when, rather than the title.

`meetings search QUERY --meaning` finds meetings by meaning instead of exact words, in any language, best match first, also narrowed by `--from`, `--to` and `--folder`. Each result adds `score` and up to three `passages` with `source` (`note`, `summary`, `transcript`), `start_ms` for transcript passages and an `excerpt`; `data.index` says how many meetings were searched. Use it when the user describes a topic but not its words. It needs Search by meaning turned on in the desktop app and exits with `semantic_search_unavailable` (exit code 6) otherwise; then fall back to word search.

`doctor` exits with status 1 when its response contains `ready: false`.

Read transcripts in bounded word pages:

```bash
librelog --json meetings transcript MEETING_ID --limit 200 --offset 0
```

Read the meeting being recorded right now (the last 5 minutes by default), or follow it as it goes:

```bash
librelog --json meetings live --minutes 5
librelog meetings live --follow
librelog --json meetings screens MEETING_ID
librelog --json meetings captures MEETING_ID
librelog --json meetings doubtful MEETING_ID --clips ./clips
librelog --json meetings status
```

`meetings status` needs the app's local transcription API on; it says whether a meeting is recording, its input levels and the progress of the last meeting's final transcription. `--follow` prints each change.

`meetings live` exits with `not_found` (exit code 2) when no meeting is being recorded. `meetings dashboard` is an interactive terminal view for people, not agents: suggest it, don't run it. With `--follow --json` it prints one turn per line until the recording stops.

`meetings screens` lists what was on the shared screen, oldest first, with a description when the user turned descriptions on. Without an ID it reads the meeting being recorded now.

`meetings captures` lists the screenshots, recordings, GIFs and annotations the user attached to the meeting, oldest first, with their files on this computer and what was being said around each. Read the files next to the transcript when asked for tasks or a write-up of what was shown. Without an ID it reads the meeting being recorded now.

`meetings doubtful` lists the parts of a transcript its model was unsure of, with the words' confidence. Check them before relying on a name or number there. `--clips DIR` saves each one's audio as an MP3 and needs the app open with its local transcription API on; leave it out when the app is closed. `confidence_available: false` means the model reports none, not that the transcript is right.

JSON success responses contain `schema_version`, `command`, `data`, and optional `pagination`. Continue from `pagination.next_offset` only when more context is necessary.

Export is intended for an explicit user request to save or transfer a complete meeting:

```bash
librelog meetings export MEETING_ID --format markdown --output meeting.md
librelog meetings export MEETING_ID --format markdown --no-frontmatter
librelog meetings export MEETING_ID --format json --output meeting.json
librelog meetings export MEETING_ID --format srt --output meeting.srt
```

Export refuses to replace an existing file. Pass `--force` only after the user explicitly approves overwriting that exact path.

Markdown exports start with a YAML header (`title`, `date`, `participants`, `tags`, `action_items`, `decisions`); `--no-frontmatter` leaves it out. Markdown exports label transcript paragraphs with speaker names when word-level speaker information is available. Exports without that information retain flat text. JSON exports can include optional `speakers` and `speaker_context` fields. `--format srt` and `--format vtt` write only the transcript as subtitles, one cue per speaker turn, with long turns split at sentence ends.

Global database overrides:

```bash
librelog --db-path /path/to/app.db --json meetings list
librelog --base /path/to/librelog-data --json meetings list
```

### Dictation, transcription and vocabulary

Dictation and vocabulary changes need the desktop app open with **Settings → Agents and integrations → Local transcription API** turned on; the CLI finds its address and token in the `transcription-api.json` file beside `app.db`. Without it they fail with `local_api_unavailable` (exit 5). `transcribe` and `summarize` fall back to the on-device model when the app isn't reachable. Only start, stop or cancel a dictation, or transcribe or summarize a file, when the user asks: a dictation records the microphone, and `summarize` sends the transcript to the AI provider.

```bash
librelog --json dictation status
librelog dictation start
librelog dictation stop
librelog dictation toggle
librelog dictation cancel
librelog dictation start --print
librelog transcribe recording.wav --format text
librelog --json transcribe recording.wav --words --language en --processing rules
librelog transcribe recording.wav --format srt --out recording.srt
librelog transcribe recording.m4a --engine local --model ~/models/ggml-base.bin
librelog summarize recording.m4a --out summary.md
librelog --json summarize transcript.txt --provider ollama --llm-model llama3.2 --base-url http://127.0.0.1:11434/v1
```

`dictation start --print` waits until the dictation ends and prints its text instead of typing it, and `--mic NAME` records that one dictation from another microphone; it fails with `api_code` `no_speech`, `busy` or `cancelled`. `transcribe` takes `--format text|json|srt|vtt|verbose_json`, `--words` (word timestamps, `verbose_json`), `--processing none|rules|cleanup` and `--out FILE` (`--force` replaces an existing file only after the user approves). `--engine auto|app|local` picks the running app or the CLI's own on-device model, and `--model FILE` (or `LIBRELOG_STT_MODEL`) names a model file. `process TEXT` (or standard input) applies dictation's `--processing rules|cleanup` to a text in the running app. `summarize FILE` transcribes audio, or reads a `.txt`, `.md`, `.srt` or `.vtt` transcript, and prints a Markdown summary from the provider and model selected in Librelog, or `--provider`, `--llm-model` and `--base-url`; a provider that needs a key reads it from `LIBRELOG_LLM_API_KEY`, never from a flag. Ask the user before summarizing with a remote provider.

Dictation history and the vocabulary read the local database and work with the app closed:

```bash
librelog --json dictation history --query "invoice" --app Mail --limit 20 --offset 0
librelog --json vocabulary list
librelog --json vocabulary add Librelog --sounds-like "libre log"
librelog --json vocabulary remove Librelog --sounds-like "libre log"
librelog --json vocabulary remove Librelog
librelog --json vocabulary replacements list
librelog --json vocabulary replacements add "my email" "me@example.com"
librelog --json vocabulary replacements remove "my email"
```

Vocabulary edits change the user's Dictionary: make them only when asked. Limits: 64 characters per term or spelling, 500 terms, 16 spellings per term, 100 replacements. `applied_in_running_app: false` means the app uses the change after it next reads its settings.

### Annotations

```bash
librelog --json annotations list --limit 5
librelog --json annotations get ANNOTATION_ID
librelog --json annotations frame ANNOTATION_ID 2 --region 0.5,0,0.5,0.5 --out frame.png
librelog --json annotations bundle ANNOTATION_ID --out annotation.zip
librelog --json annotations request "Show me how the menu jumps" --from "Claude Code" --wait 300
```

`annotations request` asks the user to record their screen for you and waits; they start it or decline (`data.state`). It needs the app's local transcription API. Don't ask again after `declined`.

`annotations frame` saves a key frame, or a region of it as fractions of the frame, to read small text the contact sheet shrinks. `annotations bundle` packs the whole annotation into one zip. `--out` refuses an existing file without `--force`.

### Recording

```bash
librelog --json record start --title "Weekly sync" --folder "Clients/ACME"
librelog --json record pause
librelog --json record resume
librelog --json record mute
librelog --json record unmute
librelog --json record stop
```

`mute` and `unmute` change only the user's own microphone in the recording: the rest of the meeting is still recorded, and the call app is not changed. Control the recording only when the user asks. It needs the app open with its local transcription API on.

### Settings

```bash
librelog --json settings list
librelog --json settings get dictation_sound_volume
librelog --json settings set auto_summary false
```

`settings set` changes the user's app: only when they ask. It accepts only the keys `settings list` shows, with a value of their type and range. `applied_in_running_app: false` means the app uses the change after it next reads its settings.

### Notes and folders

Write notes only when the user asks: these commands change the user's data directly, without a proposal to review.

```bash
librelog --json notes create-folder "Clients/ACME"
librelog --json notes create --title "Call prep" --body "- Pricing" --folder "Clients/ACME"
librelog --json notes create --title "Draft" --body-file draft.md
librelog --json notes append NOTE_ID --body "Follow up on Friday"
librelog --json notes rename NOTE_ID "Call prep with ACME"
librelog --json notes move NOTE_ID "Clients/ACME"
librelog --json notes move NOTE_ID
librelog --json notes live "Decision: ship on Friday" --author "Claude"
librelog --json notes propose "Ship on Friday" --kind decision --author "Claude"
librelog --json notes live-document --after 1766480000000
```

`notes live` writes a line stamped with the time into the recording at the end of the note of the meeting being recorded now; follow the meeting with `meetings live --follow` and note decisions, questions or action items as they come up, only when the user asked you to. It fails with `not_found` when nothing is recording.

`notes propose` offers an item above the live note for the user to add or dismiss: prefer it to `notes live` for anything the user did not ask you to write down. `notes live-document` returns the live meeting's note, proposed items and what was said.

`notes create` and `notes move` need an existing folder; create it first with `notes create-folder`. `notes move` without a path takes the note out of every folder. `--body-file -` reads standard input. To replace a memo or summary that already has content, stage a proposal instead. `applied_in_running_app: false` means the app shows the change after it next loads the list.

### Managed local capture

`librelog meetings capabilities` reports managed-settings, calendar-identity, recording-attachment, capture-completion, hold-inventory (including parentless history and files without database rows), pilot-usage, and conditional-delete support without opening a database.

`librelog meetings delete` permanently removes a completed local meeting, its document history, transcripts, recordings, and derived search index. It requires `--if-export-sha256` (the SHA-256 of the complete JSON export, either as printed to stdout with its final newline or as saved with `--output`), and `--require-transcription-complete`. Close the desktop app first. A changed export or an unfinished transcript prevents deletion. An interrupted file removal can be resumed with the same meeting ID and hash.

A version 1 `managed_settings.json` beside the active `app.db` contains a `settings` object. Only supported capture settings are accepted, and secrets are rejected. Managed rows override user changes; malformed policy prevents database startup. `intelligence_disabled: true` disables all model connections, including local models. Transcription credentials remain in the OS credential store.

`meetings initialize-managed` (`librelog --json meetings initialize-managed`) creates or migrates the local database before first desktop launch. An existing `managed_settings.json` that disables intelligence is required; the desktop must be closed. No recording or permission prompt is started.

`meetings hold-list` (`librelog --json meetings hold-list`) enumerates local meeting IDs retained by sessions, child/history rows, capture-recovery markers and encrypted session revisions, including soft-deleted or missing parent rows and identities retained only by recording or legacy meeting files, in ID order. Filesystem traversal stays within the recorder sessions directory, refuses links and fails rather than truncating an oversized or unreadable inventory. Use `--limit 1..200` and `--after ID` for keyset pagination; an empty `data.ids` array ends the inventory. Managed preservation agents can use `--database-only` to page database-owned identities while separately walking and preserving recording files with durable checkpoints. This mode skips filesystem discovery; its pages alone do not establish a complete hold inventory.

`meetings hold-export` (`librelog --json meetings hold-export MEETING_ID`) streams meeting-owned database cells and retained revisions from one read transaction as NDJSON. Each bounded cell frame carries the table, row key, column, SQLite storage type, byte offset, total length, and base64 bytes. Integer and REAL cells use round-trip text; TEXT and BLOB bytes remain exact. The header identifies the meeting and schema and lists `recording_locations` relative to the recorder sessions directory; sequences and the final SHA-256 cover every preceding line including its newline. An absent end frame means an incomplete snapshot. The archive includes tombstoned documents, live transcript deltas, per-session raw capture-recovery memos and related encrypted revisions. A parent session row is not required when owned records or meeting files remain. A files-only archive has no database cell frames; its header still identifies every discovered location, including moved copies. It excludes global settings, provider credentials and unrelated meetings. Recording files are preserved separately by the managed agent. With `--database-only`, the archive skips filesystem discovery and sets `recording_files_separate: true` with an empty `recording_locations` array. The agent must complete its separate file inventory and verify each catalogued attachment before treating preservation as complete. This local preservation archive is separate from normal meeting export and must not enter knowledge intake.

`meetings pilot-usage` requires `--json`. Supply `--from-ms` and `--until-ms` as Unix milliseconds for a half-open UTC window of at most 366 days. The command reads capture intervals from the native stop registry's locally persisted measurement ledger. It returns clocks, requested-live and live-at-stop flags, and coverage counts without meeting identifiers, text, titles, invitees, or provider credentials. The ledger is recorded for managed capture with intelligence disabled; it survives deletion of meeting content. Pauses are separate intervals. Older recordings, interrupted persistence, and pending sessions can leave coverage incomplete; inspect `unmeasured_stops`, `invalid_metadata_records`, `pending_sessions`, and `legacy_sessions_without_measurement`. Empty results do not prove no calls occurred. Capture durations and requested-live overlap measure recorder use, not provider billing or successful Teams capture. No report is uploaded automatically.

## Import local audio

Use `librelog --json meetings import FILE --request-key KEY` when the user asks to import a recording. The updated desktop app must be open on the same database; configured providers may receive audio and charge for processing. Optional `--title`, `--folder` (existing folder), and `--wait --timeout 3600` are supported. Save `meeting_id` and `job_id`. Poll `librelog --json meetings import-status JOB_ID`, or inspect `processing_status` and `recording_import` in local `meetings get`. Timeout exit 2 does not cancel work. A completed import may report a skipped summary. Reuse the request key for retries, never silently create a second job after failure. SRT/VTT files are not supported.

Back up everything to one file, look into it, and add what is missing from it:

```bash
librelog --json backup create ~/librelog.librelog-backup
librelog --json backup inspect ~/librelog.librelog-backup --verify
librelog --json backup restore ~/librelog.librelog-backup --dry-run
```

`backup restore` without `--dry-run` writes to the user's library: show what it would add and ask first. It changes and deletes nothing. A backup made here has no API keys and no sensitive meetings, and it is not encrypted; tell the user when you make one.
