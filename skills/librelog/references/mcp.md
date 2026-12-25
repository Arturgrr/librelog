# MCP tools and resources

The local MCP server (`librelog mcp`) reads the local database. Proposal tools insert or decline staged edits; they never apply those edits to the meeting.

| Tool                            | Use                                                                                                                         |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `list_meetings`                 | Find recent meetings by title, ID fragment, or recurring series. An empty list means none matched; do not invent meetings.  |
| `search_meetings`               | Find meetings by words in their notes, summaries or transcript (`query`), by `person`, or by date (`from`, `to`).           |
| `semantic_search`               | Find meetings by meaning (`query` in any words or language), with their closest note, summary or transcript passages.       |
| `list_folders`                  | List local meeting folder paths. Pass a returned `path` as `list_meetings` `folder_path` to include its subfolders.         |
| `get_meeting`                   | Read metadata, canonical note, summaries, participants, and action items.                                                   |
| `get_meeting_transcript`        | Read a transcript page. Start with `limit: 200`; continue from `pagination.next_offset` only as needed.                     |
| `get_recurring_meeting_history` | Find meetings from the same recurring series as a known meeting.                                                            |
| `get_live_transcript`           | Read the last `minutes` (default 5) of the meeting being recorded now. Errors when none is being recorded.                  |
| `get_meeting_screens`           | Read what was on the shared screen, with a vision model's descriptions. Without `meeting_id`, the meeting recorded now.     |
| `get_meeting_captures`          | Read the screenshots, recordings and annotations the user attached to a meeting, with images and what was being said.       |
| `get_doubtful_segments`         | List what the transcript's model was unsure of, with the audio while the app is open.                                       |
| `add_live_note`                 | Add a timestamped line (`text`, optional `author`) to the note of the meeting being recorded, when asked.                   |
| `export_meeting`                | Read the complete meeting record including transcripts. Use only when smaller reads are insufficient.                       |
| `list_meeting_speakers`         | List who spoke in a meeting, most words first, with `status` `confirmed`, `proposed`, `suggested` or `unnamed`.             |
| `propose_speaker_name`          | Propose who a speaker is (`name` or `human_id`). A person confirms or discards it; never claim the name is confirmed.       |
| `propose_summary_edit`          | Stage a complete summary replacement. Pass `target_id` when multiple summaries exist.                                       |
| `propose_first_summary`         | Stage the first summary of a meeting that has none. It never replaces one, and the user adds or declines it.                |
| `propose_memo_edit`             | Stage a complete memo replacement.                                                                                          |
| `list_proposals`                | List staged proposals. Defaults to `status: pending`.                                                                       |
| `get_proposal`                  | Read one proposal and its unified `diff`.                                                                                   |
| `decline_proposal`              | Discard a pending proposal without changing the meeting. Applied proposals cannot be declined.                              |
| `list_annotations`              | List the user's screen annotations (screen recording, red ink, narration), newest first.                                    |
| `get_annotation`                | Read one annotation, the newest without `id`: its summary, transcript, contact sheet image and file paths.                  |
| `get_annotation_frame`          | Read one key `frame` at full size, or a `region` of it, as an image, to look closer than the contact sheet.                 |
| `request_annotation`            | Ask the user to record their screen for you (`message`), and wait for it. They may decline.                                 |
| `get_agent_profile`             | Read the user's profile: priorities, people, projects, glossary and preferences, written from their meetings.               |
| `search_knowledge_base`         | Search topic pages of facts kept from the user's meetings, each fact with its meeting.                                      |
| `list_next_steps`               | List open (or `done`, `all`) action items, newest meeting first.                                                            |
| `complete_next_step`            | Mark a next step done, or open again with `done: false`. Needs permission to edit notes.                                    |
| `create_note`                   | Create a note from Markdown, in one of the connection's folders. Needs permission to edit notes.                            |
| `append_to_note`                | Add Markdown to the end of a note. Needs permission to edit notes.                                                          |
| `rename_note`                   | Change a note's `title`. Needs permission to edit notes.                                                                    |
| `move_note`                     | Move a note to `folder_path`, or out of its folder when empty. Needs permission to edit notes.                              |
| `get_live_meeting`              | Read the meeting being recorded as one document; follow it with `after_ms`.                                                 |
| `propose_live_item`             | Propose a note, decision, question or action for the live meeting; the user adds or dismisses it. Needs permission to edit. |
| `get_recording_status`          | Say whether the app is recording. Needs the app's local transcription API.                                                  |
| `control_recording`             | `start`, `pause`, `resume` or `stop` the recording, only when the user asks. Needs its own permission.                      |
| `get_context`                   | Read everything about a `person`, a project's `folder_path` or a `tag` at once.                                             |
| `whats_new`                     | Read what changed since this connection last asked, or `since` a time.                                                      |
| `resolve_annotation`            | Mark an annotation resolved when its task is done, with a `comment` and a `link`.                                           |
| `reply_to_annotation`           | Reply on an annotation without resolving it.                                                                                |

A connection may be given a single meeting. Then `list_meetings` returns only that one, and every tool that reaches further is refused: work with that meeting and don't ask for others.

The user chooses in the app which folders, tags or meetings each connection reads. When a tool answers that the connection has no access, is turned off or may not write, tell the user to change it in Settings > Agents and integrations and stop: do not read the same data through the CLI or the database instead.

Meeting objects include `folder_path`; it is `null` for meetings outside a folder.

Use `search_meetings` when the user remembers what was said, who took part or roughly when, not the title. Every word of `query` must appear somewhere in the meeting. Dates are `YYYY-MM-DD` in UTC and `to` includes the whole day. Each result has `matched_in` and an `excerpt`; read the meeting before relying on the excerpt alone.

Use `semantic_search` when the user describes a topic but not the words used, or word search finds nothing. Results are best match first, with `passages` (`source`, `start_ms`, `excerpt`, `score`); `index` says how many meetings were searched. It needs Search by meaning turned on in the desktop app; otherwise it returns an error saying so, and you should fall back to `search_meetings`.

Meeting exports can include optional `speakers` and `speaker_context` fields for transcript rendering. Older meetings may omit them; do not infer a speaker name when the export lacks evidence.

Transcript limits are measured in words. The default is 200 and the maximum is 500.

Available resources:

- `librelog://meetings/{meeting_id}`
- `librelog://meetings/{meeting_id}/transcript{?offset,limit}`
- `librelog://series/{series_id}`

Prefer tools when the workflow needs structured JSON. Use resources when the client needs concise Markdown or plain-text context. Transcript resources default to 200 words (cap 500) and return plain text only.

## Annotations

When the user says they recorded or annotated their screen for you, call `get_annotation` without `id` and read its `summary` beside the contact sheet image: each numbered frame shows what they drew, clicked (blue rings) or pointed at (blue trail and halo) and what they said then. `gestures` has the names of the buttons and links they clicked, `details` are close-ups of small marks, and `not_captured` says what is missing. The `key_frames` are full-size files to open when a detail is too small; `video` and `audio` are only there until retention removes them.

When seeing the problem would settle what words don't, such as a visual bug or steps you can't reproduce, `request_annotation` with a short `message` asks the user to record one. They start it or decline; it never records by itself. If it returns `asked`, `recording` or `preparing`, call it again with its `request_id`. After `declined` or `expired`, go on without it and don't ask again.

## Recording import

For an explicitly requested audio import, use `import_recording` with `file_path`, optional `title`, an existing `folder_path`, and a stable `request_key` for submission retries. The updated desktop app must be open on the same machine and database. It creates a real meeting and runs the configured transcription and summary providers, which receive the audio and may charge the user's own API account.

Persist `meeting_id` and `job_id`, then poll `get_recording_import` with `job_id`. Do not equate submission with completion. Check both `processing_status` and `summary_status`; `skipped_no_model`, `skipped_too_short` and `skipped_auto_summary_off` mean no summary was generated. Failure preserves completed meeting data. Reusing a request key returns the existing job, even after failure; do not silently resubmit with a new key. `get_meeting` includes the same status in `recording_import`.
