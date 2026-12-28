use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

use anlg_agent_access::{DEFAULT_TRANSCRIPT_LIMIT, MAX_TRANSCRIPT_LIMIT};

#[derive(Debug, Parser)]
#[command(
    name = "librelog",
    version = crate::VERSION,
    about = "Access Librelog from the command line"
)]
pub struct Args {
    #[arg(
        long,
        global = true,
        env = "LIBRELOG_BASE",
        hide_env_values = true,
        value_name = "DIR"
    )]
    pub base: Option<PathBuf>,

    #[arg(
        long,
        global = true,
        env = "LIBRELOG_DB_PATH",
        hide_env_values = true,
        value_name = "FILE"
    )]
    pub db_path: Option<PathBuf>,

    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

impl Args {
    pub fn needs_write(&self) -> bool {
        matches!(
            self.command,
            Command::Proposals {
                command: ProposalCommand::Create { .. } | ProposalCommand::Decline { .. },
            } | Command::Meetings {
                command: MeetingCommand::Import { .. } | MeetingCommand::Dashboard { .. },
                ..
            } | Command::Speakers {
                command: SpeakerCommand::Name { .. }
                    | SpeakerCommand::Confirm { .. }
                    | SpeakerCommand::Discard { .. },
            } | Command::Mcp { .. }
                | Command::Record {
                    command: RecordCommand::Start { .. },
                }
                | Command::Notes { .. }
                | Command::Backup {
                    command: BackupCommand::Restore { .. },
                }
                | Command::Settings {
                    command: SettingCommand::Set { .. },
                }
                | Command::Vocabulary {
                    command: VocabularyCommand::Add { .. }
                        | VocabularyCommand::Remove { .. }
                        | VocabularyCommand::Replacements {
                            command: ReplacementCommand::Add { .. }
                                | ReplacementCommand::Remove { .. },
                        },
                }
        )
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check the local CLI and database connection without changing data
    Doctor,
    /// Browse and export meetings
    Meetings {
        #[command(subcommand)]
        command: MeetingCommand,
    },
    /// Create notes and folders, and add to, rename or move notes
    Notes {
        #[command(subcommand)]
        command: NoteCommand,
    },
    /// Propose meeting edits for desktop review
    Proposals {
        #[command(subcommand)]
        command: ProposalCommand,
    },
    /// List a meeting's speakers and name, confirm or discard who they are
    Speakers {
        #[command(subcommand)]
        command: SpeakerCommand,
    },
    /// Run the Librelog MCP server over stdio
    Mcp {
        /// The name this agent connection goes by in the app's Developers settings,
        /// where the person chooses what it reads; the agent's own name when
        /// left out.
        #[arg(long, env = "LIBRELOG_MCP_CONNECTION", value_name = "NAME")]
        connection: Option<String>,
        /// Wait for the person to choose what this agent reads, instead of
        /// starting with what agents set up before 0.22 could read
        #[arg(long)]
        choose_access: bool,
        /// Write an .mcpb bundle that installs this server in clients with a click, and exit
        #[arg(long, value_name = "FILE", conflicts_with = "http")]
        bundle: Option<PathBuf>,
        /// Serve over HTTP on 127.0.0.1 instead of stdio, for clients that take a URL
        #[arg(long)]
        http: bool,
        #[arg(long, default_value_t = crate::mcp_http::default_port(), requires = "http", help = "Port for --http; 0 picks a free one")]
        port: u16,
        /// The bearer token --http asks for; a new one is printed when left out
        #[arg(
            long,
            env = "LIBRELOG_MCP_TOKEN",
            hide_env_values = true,
            value_name = "TOKEN"
        )]
        token: Option<String>,
        /// Stop --http when standard input closes
        #[arg(long, requires = "http", hide = true)]
        until_stdin_closes: bool,
    },
    /// Ask the running app to record a meeting, mute your microphone, pause, resume or stop
    Record {
        #[command(subcommand)]
        command: RecordCommand,
    },
    /// Control dictation in the running app and read its history
    Dictation {
        #[command(subcommand)]
        command: DictationCommand,
    },
    /// Edit the Dictionary terms, misheard spellings and replacements dictation uses
    Vocabulary {
        #[command(subcommand)]
        command: VocabularyCommand,
    },
    /// Read screen annotations, zoom into their key frames and pack one into a single file
    Annotations {
        #[command(subcommand)]
        command: AnnotationCommand,
    },
    /// Read and change the app settings agents may change
    Settings {
        #[command(subcommand)]
        command: SettingCommand,
    },
    /// Save the notes, recordings and settings to one file, and restore from it what is missing
    Backup {
        #[command(subcommand)]
        command: BackupCommand,
    },
    /// Transcribe an audio file on this computer, through the app when it runs
    Transcribe {
        file: PathBuf,
        #[arg(long, help = "Language code such as en or pt-BR")]
        language: Option<String>,
        #[arg(long, value_enum, help = "Output format (default text)")]
        format: Option<TranscriptFormat>,
        #[arg(long, help = "Include word timestamps (verbose_json)")]
        words: bool,
        #[arg(long, value_enum, default_value_t = Processing::None)]
        processing: Processing,
        #[command(flatten)]
        engine: EngineArgs,
        #[arg(short, long, value_name = "FILE")]
        out: Option<PathBuf>,
        #[arg(long, requires = "out", help = "Replace an existing output file")]
        force: bool,
    },
    /// Process a text with dictation's rules or AI cleanup in the running app
    Process {
        /// The text, or - (or nothing) to read standard input
        text: Option<String>,
        #[arg(long, value_enum, default_value_t = Processing::Rules)]
        processing: Processing,
        #[arg(long, help = "Language code such as en or pt-BR")]
        language: Option<String>,
    },
    /// Summarize an audio file or a transcript with the configured AI provider
    Summarize {
        #[arg(help = "Audio, or a .txt, .md, .srt or .vtt transcript")]
        file: PathBuf,
        #[arg(long, help = "Language code of the audio, such as en or pt-BR")]
        language: Option<String>,
        #[command(flatten)]
        engine: EngineArgs,
        #[command(flatten)]
        llm: LlmArgs,
        #[arg(short, long, value_name = "FILE")]
        out: Option<PathBuf>,
        #[arg(long, requires = "out", help = "Replace an existing output file")]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum BackupCommand {
    /// Write a backup without API keys or passwords, and without sensitive meetings
    Create {
        file: PathBuf,
        #[command(flatten)]
        leave_out: BackupLeaveOut,
        #[arg(long, help = "Replace an existing file")]
        force: bool,
    },
    /// Show what a backup holds
    Inspect {
        file: PathBuf,
        #[arg(
            long,
            help = "Read the whole file and check that nothing in it is damaged"
        )]
        verify: bool,
    },
    /// Add what is missing here, and change or delete nothing
    Restore {
        file: PathBuf,
        #[arg(long, help = "Only show what it would add")]
        dry_run: bool,
        #[command(flatten)]
        leave_out: BackupLeaveOut,
        #[arg(long, help = "Leave the settings as they are")]
        no_settings: bool,
    },
}

#[derive(Debug, Clone, Copy, clap::Args)]
pub struct BackupLeaveOut {
    #[arg(long, help = "Leave out the audio of meetings and dictations")]
    pub no_recordings: bool,
    #[arg(
        long,
        help = "Leave out screenshots, screen recordings and annotations"
    )]
    pub no_captures: bool,
    #[arg(long, help = "Leave out the dictation history")]
    pub no_dictations: bool,
}

#[derive(Debug, Clone, clap::Args)]
pub struct EngineArgs {
    #[arg(long, value_enum, default_value_t = Engine::Auto)]
    pub engine: Engine,
    #[arg(
        long,
        env = "LIBRELOG_STT_MODEL",
        value_name = "FILE",
        help = "A GGUF or whisper.cpp model file to run on this computer"
    )]
    pub model: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Engine {
    /// The running app when its local API is on, else this computer
    #[default]
    Auto,
    /// The running app's local API
    App,
    /// A downloaded on-device model, without the app
    Local,
}

#[derive(Debug, Clone, clap::Args)]
pub struct LlmArgs {
    #[arg(
        long,
        env = "LIBRELOG_LLM_PROVIDER",
        help = "Provider ID such as openai, anthropic or ollama (default: the app's)"
    )]
    pub provider: Option<String>,
    #[arg(
        long = "llm-model",
        env = "LIBRELOG_LLM_MODEL",
        help = "Model ID (default: the app's)"
    )]
    pub llm_model: Option<String>,
    #[arg(
        long,
        env = "LIBRELOG_LLM_BASE_URL",
        help = "API base URL, such as http://127.0.0.1:11434/v1"
    )]
    pub base_url: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum NoteCommand {
    /// Create a note, optionally with Markdown text and in a folder
    Create {
        #[arg(long)]
        title: String,
        #[command(flatten)]
        body: NoteBody,
        #[arg(
            long,
            value_name = "PATH",
            help = "An existing folder, such as Projects/Launch"
        )]
        folder: Option<String>,
    },
    /// Add Markdown text to the end of a note
    Append {
        id: String,
        #[command(flatten)]
        body: RequiredNoteBody,
    },
    /// Change a note's title
    Rename { id: String, title: String },
    /// Move a note into a folder, or out of every folder when none is given
    Move {
        id: String,
        #[arg(value_name = "PATH")]
        folder: Option<String>,
    },
    /// Create a folder and any parent folders it needs
    CreateFolder {
        #[arg(value_name = "PATH")]
        path: String,
    },
    /// Add a line, stamped with the time into the recording, to the note of the meeting being recorded
    Live {
        text: String,
        #[arg(long, help = "Who writes it, such as the agent's name")]
        author: Option<String>,
    },
    /// Propose a note, decision, question or action item for the meeting being recorded, for the user to add or dismiss
    Propose {
        text: String,
        #[arg(long, value_enum, default_value_t = LiveItemKind::Note)]
        kind: LiveItemKind,
        #[arg(long, help = "Who proposes it, such as the agent's name")]
        author: Option<String>,
    },
    /// Show the meeting being recorded as one document: its note, what agents proposed and what was said
    LiveDocument {
        #[arg(
            long,
            value_name = "UNIX_MS",
            help = "Only what was said after this time"
        )]
        after: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum LiveItemKind {
    Note,
    Decision,
    Question,
    Action,
}

impl From<LiveItemKind> for anlg_agent_access::LiveItemKind {
    fn from(kind: LiveItemKind) -> Self {
        match kind {
            LiveItemKind::Note => Self::Note,
            LiveItemKind::Decision => Self::Decision,
            LiveItemKind::Question => Self::Question,
            LiveItemKind::Action => Self::Action,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct NoteBody {
    #[arg(long, value_name = "MARKDOWN", conflicts_with = "body_file")]
    pub body: Option<String>,
    #[arg(
        long,
        value_name = "FILE",
        help = "Read the Markdown from a file, or - for standard input"
    )]
    pub body_file: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct RequiredNoteBody {
    #[arg(long, value_name = "MARKDOWN")]
    pub body: Option<String>,
    #[arg(
        long,
        value_name = "FILE",
        help = "Read the Markdown from a file, or - for standard input"
    )]
    pub body_file: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum RecordCommand {
    /// Record a meeting in a new note, or in the note given
    Start {
        #[arg(long, value_name = "ID", conflicts_with_all = ["title", "folder"], help = "Record into this note")]
        note: Option<String>,
        #[arg(long, help = "Title of the new note")]
        title: Option<String>,
        #[arg(
            long,
            value_name = "PATH",
            help = "Folder of the new note; created when missing"
        )]
        folder: Option<String>,
    },
    /// Pause the recording
    Pause,
    /// Go on with a paused recording
    Resume,
    /// Leave your microphone out of the recording; everyone else is still recorded
    Mute,
    /// Record your microphone again
    Unmute,
    /// Stop the recording
    Stop,
}

#[derive(Debug, Subcommand)]
pub enum DictationCommand {
    /// Start dictating, as pressing the dictation shortcut does
    Start {
        /// Wait for the dictation to end and print its text instead of typing it
        #[arg(long)]
        print: bool,
        /// Record this dictation from another microphone, by its name as
        /// Settings > Audio lists it
        #[arg(long, value_name = "NAME")]
        mic: Option<String>,
    },
    /// Stop recording and type the text, as releasing the shortcut does
    Stop,
    /// Start dictating, or stop if a dictation is recording
    Toggle,
    /// Discard the dictation being recorded
    Cancel,
    /// Show whether dictation is on, recording or transcribing
    Status,
    /// List recent dictations, newest first
    History {
        #[arg(short, long, help = "Case-insensitive text to look for")]
        query: Option<String>,
        #[arg(long, help = "Only dictations into apps whose name contains this")]
        app: Option<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum results (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of results to skip")]
        offset: u32,
    },
}

#[derive(Debug, Subcommand)]
pub enum VocabularyCommand {
    /// List Dictionary terms with their misheard spellings, and replacements
    List,
    /// Add a Dictionary term, or misheard spellings to one
    Add {
        term: String,
        #[arg(long = "sounds-like", value_name = "SPELLING")]
        sounds_like: Vec<String>,
    },
    /// Remove a Dictionary term, or only some of its misheard spellings
    Remove {
        term: String,
        #[arg(long = "sounds-like", value_name = "SPELLING")]
        sounds_like: Vec<String>,
    },
    /// Phrases said in dictation and what is typed instead
    Replacements {
        #[command(subcommand)]
        command: ReplacementCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum AnnotationCommand {
    /// List annotations, newest first
    List {
        #[arg(long, default_value_t = crate::annotations::DEFAULT_LIMIT, value_parser = clap::value_parser!(u32).range(1..=100), help = "Maximum results (1-100)")]
        limit: u32,
    },
    /// Show an annotation's summary, transcript and file paths, the newest without an id
    Get { id: Option<String> },
    /// Save one key frame as a PNG, or only a region of it to look closer
    Frame {
        #[arg(help = "Annotation id from `annotations list`")]
        id: String,
        #[arg(help = "Key frame number, as drawn on it (1 is the first)")]
        frame: u32,
        #[arg(
            long,
            value_name = "X,Y,W,H",
            help = "Fractions of the frame from its top-left, such as 0.5,0,0.5,0.5 for the top-right quarter"
        )]
        region: Option<crate::annotations::Region>,
        #[arg(short, long, value_name = "FILE")]
        out: PathBuf,
        #[arg(long, help = "Replace an existing output file")]
        force: bool,
    },
    /// Ask the person at this computer to record one; needs the app's local API
    Request {
        #[arg(help = "What to show, as they will read it")]
        message: String,
        #[arg(long, help = "Who asks, such as Claude Code")]
        from: Option<String>,
        #[arg(long, value_name = "SECONDS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(0..=1800), help = "How long to wait for it")]
        wait: u64,
    },
    /// Pack an annotation's folder into one zip file
    Bundle {
        #[arg(help = "Annotation id from `annotations list`")]
        id: String,
        #[arg(short, long, value_name = "FILE")]
        out: PathBuf,
        #[arg(long, help = "Replace an existing output file")]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum SettingCommand {
    /// List the settings this command can change, with their values and allowed values
    List,
    /// Show one setting's value
    Get { key: String },
    /// Change a setting; the running app applies it at once when its local API is on
    Set {
        key: String,
        #[arg(help = "true or false, a number, or one of the setting's choices")]
        value: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ReplacementCommand {
    /// List replacements
    List,
    /// Add a replacement, or change what an existing one types
    Add { from: String, to: String },
    /// Remove a replacement
    Remove { from: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum TranscriptFormat {
    Text,
    Json,
    Srt,
    Vtt,
    #[value(name = "verbose_json")]
    VerboseJson,
}

impl TranscriptFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Json => "json",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::VerboseJson => "verbose_json",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Processing {
    /// The words as the model heard them
    #[default]
    None,
    /// Dictation's replacements, Dictionary spellings and style, without AI
    Rules,
    /// The rules and dictation's AI cleanup
    Cleanup,
}

impl Processing {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Rules => "rules",
            Self::Cleanup => "cleanup",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum SpeakerCommand {
    /// List who spoke in a meeting, most words first, and whether each name is confirmed
    List {
        #[arg(long = "meeting")]
        meeting_id: String,
    },
    /// Name a speaker, reusing the contact with that name or creating one
    Name {
        #[arg(long = "meeting")]
        meeting_id: String,
        #[arg(help = "Speaker id or number from `speakers list`")]
        speaker: String,
        #[arg(
            required_unless_present = "human_id",
            conflicts_with = "human_id",
            help = "The person's name"
        )]
        name: Option<String>,
        #[arg(
            long,
            value_name = "ID",
            help = "An existing contact's id, instead of a name"
        )]
        human_id: Option<String>,
        #[arg(
            long,
            help = "Save it as a proposal to confirm or discard later, as an agent's guess"
        )]
        propose: bool,
    },
    /// Keep a speaker's proposed or suggested name
    Confirm {
        #[arg(long = "meeting")]
        meeting_id: String,
        speaker: String,
    },
    /// Drop a speaker's proposed name, keeping any name a person chose
    Discard {
        #[arg(long = "meeting")]
        meeting_id: String,
        speaker: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProposalCommand {
    /// Stage a summary or memo replacement for desktop review
    Create {
        #[arg(long = "meeting")]
        meeting_id: String,
        #[arg(long, value_enum)]
        kind: ProposalKind,
        #[arg(long = "target")]
        target_id: Option<String>,
        #[arg(long, required_unless_present = "content_file")]
        content: Option<String>,
        #[arg(long, value_name = "FILE", required_unless_present = "content")]
        content_file: Option<PathBuf>,
    },
    /// List staged meeting proposals
    List {
        #[arg(long = "meeting")]
        meeting_id: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum results (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of results to skip")]
        offset: u32,
    },
    /// Show one proposal and its unified diff
    Show { id: String },
    /// Decline a pending proposal without changing the meeting
    Decline { id: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ProposalKind {
    Summary,
    Memo,
}

impl ProposalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Memo => "memo",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum MeetingCommand {
    /// Import a local recording using the running desktop app
    Import {
        file: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        request_key: Option<String>,
        #[arg(long)]
        wait: bool,
        #[arg(long, default_value_t = 3600, value_parser = clap::value_parser!(u64).range(1..=86400))]
        timeout: u64,
    },
    /// Read durable status for a recording import
    ImportStatus { id: String },
    /// Read local capture intervals without meeting content or identifiers
    PilotUsage {
        #[arg(long)]
        from_ms: i64,
        #[arg(long)]
        until_ms: i64,
    },
    /// List all persisted local meetings for preservation, including deleted rows
    HoldList {
        #[arg(long, default_value = "")]
        after: String,
        #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
        /// Skip filesystem discovery when a separate resumable file walk is used
        #[arg(long)]
        database_only: bool,
    },
    /// Stream raw local meeting history as NDJSON for encrypted preservation
    HoldExport {
        id: String,
        /// Archive database history only; recording files must be preserved separately
        #[arg(long)]
        database_only: bool,
    },
    /// Describe managed capture capabilities without opening a database
    Capabilities,
    /// Prepare the local database using an existing managed settings policy.
    InitializeManaged,
    /// Permanently remove an exact, completed local meeting and its recordings
    Delete {
        id: String,
        #[arg(long)]
        if_export_sha256: String,
        #[arg(long, required = true)]
        require_transcription_complete: bool,
    },
    /// List meetings, optionally filtered by text, recurring series, or folder
    List {
        #[arg(short, long)]
        query: Option<String>,
        #[arg(long)]
        series_id: Option<String>,
        #[arg(
            long,
            value_name = "PATH",
            help = "Folder path, including its subfolders"
        )]
        folder: Option<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum results (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of results to skip")]
        offset: u32,
    },
    /// Find meetings by words in their notes, summaries or transcript, by person, or by date
    Search {
        #[arg(
            help = "Words that must all appear (title, notes, summaries, transcript or people), or with --meaning what to look for"
        )]
        query: Option<String>,
        #[arg(
            long,
            conflicts_with_all = ["person", "offset"],
            requires = "query",
            help = "Find meetings by meaning rather than exact words, with Librelog's local search by meaning index"
        )]
        meaning: bool,
        #[arg(long, help = "Participant or speaker name or email")]
        person: Option<String>,
        #[arg(
            long,
            value_name = "DATE",
            help = "On or after this date (YYYY-MM-DD, UTC)"
        )]
        from: Option<String>,
        #[arg(
            long,
            value_name = "DATE",
            help = "On or before this date (YYYY-MM-DD, UTC)"
        )]
        to: Option<String>,
        #[arg(
            long,
            value_name = "PATH",
            help = "Folder path, including its subfolders"
        )]
        folder: Option<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum results (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of results to skip")]
        offset: u32,
    },
    /// List meeting folders, including empty and parent folders
    Folders {
        #[arg(short, long, help = "Case-insensitive folder path substring")]
        query: Option<String>,
        #[arg(long, default_value_t = anlg_agent_access::DEFAULT_FOLDER_LIST_LIMIT, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum results (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of results to skip")]
        offset: u32,
    },
    /// Show meeting metadata, notes, summaries, people, and action items
    Get { id: String },
    /// Show the note or generated summaries for a meeting
    Note {
        id: String,
        #[arg(long, value_enum, default_value_t = DocumentKind::Note)]
        kind: DocumentKind,
    },
    /// Show a bounded page of a meeting transcript
    Transcript {
        id: String,
        #[arg(long, default_value_t = DEFAULT_TRANSCRIPT_LIMIT, value_parser = clap::value_parser!(u32).range(1..=MAX_TRANSCRIPT_LIMIT as i64), help = "Maximum transcript words (1-500)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Word offset")]
        offset: u32,
    },
    /// Show what was on the meeting's shared screen, as a vision model described it
    Screens {
        /// Meeting id; the meeting being recorded now when omitted
        id: Option<String>,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum screens (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of screens to skip")]
        offset: u32,
    },
    /// Show the screenshots, recordings and annotations attached to the meeting, with their files
    Captures {
        /// Meeting id; the meeting being recorded now when omitted
        id: Option<String>,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=50), help = "Maximum captures (1-50)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of captures to skip")]
        offset: u32,
    },
    /// List the parts of a transcript its model was unsure of, and save their audio
    Doubtful {
        /// Meeting id
        id: String,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=20), help = "Maximum segments (1-20)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of segments to skip")]
        offset: u32,
        #[arg(
            long,
            value_name = "DIR",
            help = "Save each segment's audio in this folder; Librelog must be open"
        )]
        clips: Option<PathBuf>,
        #[arg(long, requires = "clips", help = "Replace clips already there")]
        force: bool,
    },
    /// List meetings from the same recurring series
    History {
        id: String,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200), help = "Maximum meetings (1-200)")]
        limit: u32,
        #[arg(long, default_value_t = 0, help = "Number of meetings to skip")]
        offset: u32,
    },
    /// Show whether Librelog is recording a meeting, its input levels and final transcription, or follow them
    Status {
        #[arg(
            short,
            long,
            help = "Print each change until interrupted, as the running app reports it"
        )]
        follow: bool,
    },
    /// Show the last minutes of the meeting Librelog is recording now, or follow it as it goes
    Live {
        #[arg(long, default_value_t = anlg_agent_access::DEFAULT_LIVE_MINUTES, value_parser = clap::value_parser!(u32).range(1..=anlg_agent_access::MAX_LIVE_MINUTES as i64), help = "Minutes back from the last word heard (1-240)")]
        minutes: u32,
        #[arg(
            short,
            long,
            help = "Keep printing new words until the recording stops"
        )]
        follow: bool,
        #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u64).range(1..=60), requires = "follow", help = "Seconds between checks while following (1-60)")]
        interval: u64,
    },
    /// Watch the meeting being recorded in the terminal, and type lines to add timestamped notes
    Dashboard {
        #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u64).range(1..=60), help = "Seconds between redraws (1-60)")]
        interval: u64,
    },
    /// Export a meeting to Markdown or JSON, or its transcript as SRT or WebVTT subtitles
    Export {
        id: String,
        #[arg(long, value_enum, default_value_t = ExportFormat::Markdown)]
        format: ExportFormat,
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        #[arg(long, requires = "output", help = "Replace an existing output file")]
        force: bool,
        #[arg(long, help = "Leave out the YAML header of a Markdown export")]
        no_frontmatter: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum DocumentKind {
    #[default]
    Note,
    Summary,
    All,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum ExportFormat {
    #[default]
    Markdown,
    Json,
    Srt,
    Vtt,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn parses_meeting_arguments() {
        let args = Args::parse_from([
            "librelog", "--json", "meetings", "list", "--query", "planning", "--limit", "10",
        ]);

        assert!(args.json);
        let Command::Meetings { command, .. } = args.command else {
            panic!("expected meetings command");
        };
        let MeetingCommand::List { query, limit, .. } = command else {
            panic!("expected list command");
        };
        assert_eq!(query.as_deref(), Some("planning"));
        assert_eq!(limit, 10);
        let Command::Meetings { command, .. } = Args::parse_from([
            "librelog",
            "meetings",
            "list",
            "--folder",
            "Projects/Launch",
        ])
        .command
        else {
            panic!("expected meetings command");
        };
        let MeetingCommand::List { folder, .. } = command else {
            panic!("expected list command");
        };
        assert_eq!(folder.as_deref(), Some("Projects/Launch"));

        let Command::Meetings { command, .. } =
            Args::parse_from(["librelog", "meetings", "folders", "--query", "acme"]).command
        else {
            panic!("expected meetings command");
        };
        assert!(matches!(
            command,
            MeetingCommand::Folders {
                query: Some(_),
                limit: 100,
                offset: 0,
            }
        ));

        let Command::Meetings { command, .. } = Args::parse_from([
            "librelog",
            "meetings",
            "export",
            "meeting-1",
            "--format",
            "vtt",
        ])
        .command
        else {
            panic!("expected meetings command");
        };
        assert!(matches!(
            command,
            MeetingCommand::Export {
                format: ExportFormat::Vtt,
                ..
            }
        ));

        let Command::Meetings { command, .. } = Args::parse_from([
            "librelog",
            "meetings",
            "transcript",
            "meeting-1",
            "--offset",
            "25",
            "--limit",
            "100",
        ])
        .command
        else {
            panic!("expected meetings command");
        };
        assert!(matches!(
            command,
            MeetingCommand::Transcript {
                offset: 25,
                limit: 100,
                ..
            }
        ));

        let Command::Meetings { command, .. } = Args::parse_from([
            "librelog",
            "meetings",
            "history",
            "meeting-1",
            "--offset",
            "10",
        ])
        .command
        else {
            panic!("expected meetings command");
        };
        assert!(matches!(
            command,
            MeetingCommand::History { offset: 10, .. }
        ));
    }

    #[test]
    fn help_exposes_mcp_and_export() {
        let help = Args::command().render_long_help().to_string();
        assert!(help.contains("meetings"));
        assert!(help.contains("mcp"));
        assert!(help.contains("doctor"));
        assert!(help.contains("proposals"));

        let Command::Meetings { command, .. } = Args::parse_from([
            "librelog",
            "meetings",
            "export",
            "meeting-1",
            "--format",
            "json",
        ])
        .command
        else {
            panic!("expected meetings command");
        };
        assert!(matches!(
            command,
            MeetingCommand::Export {
                format: ExportFormat::Json,
                ..
            }
        ));
    }

    #[test]
    fn parses_dictation_vocabulary_and_transcribe_arguments() {
        let Command::Dictation { command } =
            Args::parse_from(["librelog", "dictation", "start", "--print"]).command
        else {
            panic!("expected dictation command");
        };
        assert!(matches!(
            command,
            DictationCommand::Start {
                print: true,
                mic: None
            }
        ));

        let Command::Vocabulary { command } = Args::parse_from([
            "librelog",
            "vocabulary",
            "add",
            "Librelog",
            "--sounds-like",
            "libre log",
            "--sounds-like",
            "libra log",
        ])
        .command
        else {
            panic!("expected vocabulary command");
        };
        assert!(
            matches!(command, VocabularyCommand::Add { term, sounds_like } if term == "Librelog" && sounds_like.len() == 2)
        );

        let Command::Transcribe {
            format, processing, ..
        } = Args::parse_from([
            "librelog",
            "transcribe",
            "clip.wav",
            "--format",
            "verbose_json",
            "--processing",
            "cleanup",
        ])
        .command
        else {
            panic!("expected transcribe command");
        };
        assert_eq!(format, Some(TranscriptFormat::VerboseJson));
        assert_eq!(processing, Processing::Cleanup);
        assert!(Args::try_parse_from(["librelog", "transcribe", "clip.wav", "--force"]).is_err());
        assert!(Args::try_parse_from(["librelog", "dictation", "stop", "--print"]).is_err());
    }

    #[test]
    fn export_force_requires_an_output_path() {
        assert!(
            Args::try_parse_from(["librelog", "meetings", "export", "meeting-1", "--force"])
                .is_err()
        );
    }

    #[test]
    fn public_docs_and_skill_cover_the_command_contract() {
        let docs = include_str!("../../../docs/reference/cli.mdx");
        let skill = concat!(
            include_str!("../../../skills/librelog/references/cli.md"),
            include_str!("../../../skills/librelog/references/setup.md"),
        );
        let command = Args::command();
        let mut paths = Vec::new();
        collect_leaf_commands(&command, "", &mut paths);

        for path in paths {
            assert!(docs.contains(&path), "CLI docs are missing `{path}`");
            assert!(skill.contains(&path), "Librelog skill is missing `{path}`");
        }
        assert_options_are_documented(&command, docs);
    }

    #[test]
    fn cli_contract_matches_snapshot() {
        let contract: serde_json::Value =
            serde_json::from_str(&cli_docs::generate_json(&Args::command())).unwrap();
        insta::assert_json_snapshot!("cli_contract", canonicalize_json(contract));
    }

    fn canonicalize_json(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(object) => serde_json::Value::Object(
                object
                    .into_iter()
                    .map(|(key, value)| (key, canonicalize_json(value)))
                    .collect::<std::collections::BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            serde_json::Value::Array(values) => {
                serde_json::Value::Array(values.into_iter().map(canonicalize_json).collect())
            }
            value => value,
        }
    }

    fn collect_leaf_commands(command: &clap::Command, prefix: &str, paths: &mut Vec<String>) {
        for subcommand in command
            .get_subcommands()
            .filter(|subcommand| subcommand.get_name() != "help")
        {
            let path = if prefix.is_empty() {
                subcommand.get_name().to_string()
            } else {
                format!("{prefix} {}", subcommand.get_name())
            };
            if subcommand
                .get_subcommands()
                .any(|child| child.get_name() != "help")
            {
                collect_leaf_commands(subcommand, &path, paths);
            } else {
                paths.push(path);
            }
        }
    }

    fn assert_options_are_documented(command: &clap::Command, docs: &str) {
        for argument in command.get_arguments() {
            if let Some(long) = argument.get_long() {
                assert!(
                    docs.contains(&format!("--{long}")),
                    "CLI docs are missing `--{long}`"
                );
            }
        }
        for subcommand in command.get_subcommands() {
            assert_options_are_documented(subcommand, docs);
        }
    }
}
