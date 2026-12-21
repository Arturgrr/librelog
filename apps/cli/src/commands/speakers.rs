use crate::cli::SpeakerCommand;
use crate::{Result, output};
use anlg_agent_access::{
    ListMeetingSpeakersInput, MeetingSpeakerInput, MeetingSpeakers, NameMeetingSpeakerInput,
    SpeakerNaming,
};

pub fn operation(command: &SpeakerCommand) -> &'static str {
    match command {
        SpeakerCommand::List { .. } => "speakers.list",
        SpeakerCommand::Name { .. } => "speakers.name",
        SpeakerCommand::Confirm { .. } => "speakers.confirm",
        SpeakerCommand::Discard { .. } => "speakers.discard",
    }
}

pub async fn run(db: &anlg_db_core::Db, command: SpeakerCommand) -> Result<MeetingSpeakers> {
    let pool = db.pool();
    Ok(match command {
        SpeakerCommand::List { meeting_id } => {
            anlg_agent_access::list_meeting_speakers(pool, ListMeetingSpeakersInput { meeting_id })
                .await?
        }
        SpeakerCommand::Name {
            meeting_id,
            speaker,
            name,
            human_id,
            propose,
        } => {
            anlg_agent_access::name_meeting_speaker(
                pool,
                NameMeetingSpeakerInput {
                    meeting_id,
                    speaker,
                    name,
                    human_id,
                },
                if propose {
                    SpeakerNaming::Proposed
                } else {
                    SpeakerNaming::Confirmed
                },
            )
            .await?
        }
        SpeakerCommand::Confirm {
            meeting_id,
            speaker,
        } => {
            anlg_agent_access::confirm_meeting_speaker(
                pool,
                MeetingSpeakerInput {
                    meeting_id,
                    speaker,
                },
            )
            .await?
        }
        SpeakerCommand::Discard {
            meeting_id,
            speaker,
        } => {
            anlg_agent_access::discard_meeting_speaker_proposal(
                pool,
                MeetingSpeakerInput {
                    meeting_id,
                    speaker,
                },
            )
            .await?
        }
    })
}

pub fn emit(operation: &'static str, speakers: &MeetingSpeakers, json: bool) -> Result<()> {
    output::emit(&if json {
        output::json(operation, speakers, None)?
    } else {
        render(speakers)
    });
    Ok(())
}

fn render(speakers: &MeetingSpeakers) -> String {
    if speakers.speakers.is_empty() {
        return "No one has spoken in this meeting yet.".to_string();
    }
    speakers
        .speakers
        .iter()
        .map(|speaker| {
            let name = if speaker.is_self {
                format!("{} (you)", speaker.label)
            } else {
                speaker.label.clone()
            };
            let status = match (speaker.status.as_str(), &speaker.suggested_name) {
                ("proposed" | "suggested", Some(suggested)) => {
                    format!("{}: {suggested}", speaker.status)
                }
                (status, _) => status.to_string(),
            };
            format!(
                "{}. {name} [{status}] {} words, {} ({})\n   \"{}\"",
                speaker.number,
                speaker.word_count,
                speaker.channel,
                speaker.speaker_id,
                speaker.sample
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
