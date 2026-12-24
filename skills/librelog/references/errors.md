# Errors

## Meeting not found

List or search meetings again and use the returned ID. Do not retry a guessed ID.

## No meetings returned

An empty list means no meetings matched the query. It does not mean the local database is unavailable. Try a shorter title fragment or a folder filter before concluding that a meeting is missing. Do not invent meetings.

## Database not found

Run `librelog --json doctor`. Ask the user to open Librelog once if the database does not exist. If they keep data in a custom location, use `--db-path FILE` or `LIBRELOG_DB_PATH` after they provide the path.

## Database operation failed

Confirm the desktop app and CLI come from compatible revisions. Report the error to the user. Do not run migrations or write SQL from the agent.

## Export output exists

Choose a new path. Pass `--force` only when the user explicitly approves replacing that exact file.

## MCP server exits

Run `librelog --json meetings list` to distinguish database access from client configuration. Confirm the MCP command is `librelog` and its only required argument is `mcp`. Missing meetings and proposals are invalid parameters. Validation and conflict failures, including declining a non-pending proposal, are internal MCP errors.

## Local API unavailable

`dictation` (except `history`), `transcribe` and live vocabulary updates need the desktop app open with Settings → Agents and integrations → Local transcription API on. Ask the user to open Librelog and turn it on. Do not look for or copy the token yourself.

## App errors

`api_error` carries the app's own code in `api_code`, such as `dictation_off` (ask the user to turn dictation on), `no_local_model` (no on-device model is selected), `busy` or `no_speech`. Report it; do not retry in a loop.

With `--json`, errors contain `schema_version` and an `error` object with `code`, `message`, and `exit_code`. CLI exit codes are `1` for an operation failure, `2` for missing data, `3` for a missing database, `4` for an existing export target, `5` when the desktop app's local API can't be reached, and `6` when search by meaning has no index or model. Invalid CLI arguments use Clap's exit code and the `invalid_arguments` error code.

## Search by meaning unavailable

`meetings search --meaning` and the `semantic_search` MCP tool need Search by meaning turned on in the desktop app (Settings → Assistant), which downloads its model and indexes meetings. Ask the user to turn it on, or use `meetings search` with words, a person or dates instead.
