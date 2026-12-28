use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use crate::{
    DEFAULT_LIST_LIMIT, Error, MAX_LIST_LIMIT, MeetingListItem, Pagination, Result,
    body_to_markdown, normalize_folder_path, pagination,
};

/// SQL narrows candidates with substring checks on raw JSON; each candidate is
/// then checked against its readable text. This bounds that second pass, per
/// page: candidates passed over to reach `offset` don't count, so a page cut
/// short here can be followed by the next one.
const MAX_SCANNED_CANDIDATES: usize = 5_000;
const CANDIDATE_BATCH: i64 = 200;
const EXCERPT_CHARS: usize = 80;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SearchMeetingsInput {
    #[schemars(
        description = "Words to find, case-insensitive; every word must appear in the title, notes, summaries, transcript or people of a meeting"
    )]
    #[serde(default)]
    pub query: Option<String>,
    #[schemars(
        description = "Case-insensitive name or email of a participant or a named transcript speaker"
    )]
    #[serde(default)]
    pub person: Option<String>,
    #[schemars(
        description = "Earliest meeting date, YYYY-MM-DD or an RFC 3339 time; dates are compared in UTC"
    )]
    #[serde(default)]
    pub from: Option<String>,
    #[schemars(
        description = "Latest meeting date, YYYY-MM-DD (the whole day is included) or an RFC 3339 time"
    )]
    #[serde(default)]
    pub to: Option<String>,
    #[schemars(description = "Folder path from list_folders; includes its subfolders")]
    #[serde(default)]
    pub folder_path: Option<String>,
    #[schemars(description = "Maximum results; defaults to 20 and is capped at 200")]
    #[schemars(range(min = 1, max = 200))]
    #[serde(default)]
    pub limit: Option<u32>,
    #[schemars(description = "Number of results to skip; defaults to 0")]
    #[serde(default)]
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingSearchResult {
    #[serde(flatten)]
    pub meeting: MeetingListItem,
    /// Where the words or person were found: `title`, `note`, `summary`,
    /// `transcript` or `people`.
    pub matched_in: Vec<String>,
    /// Text around the first word found, when the query has words.
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingSearchPage {
    pub meetings: Vec<MeetingSearchResult>,
    pub pagination: Pagination,
}

pub async fn search_meetings(
    pool: &SqlitePool,
    input: SearchMeetingsInput,
) -> Result<MeetingSearchPage> {
    let limit = input
        .limit
        .unwrap_or(DEFAULT_LIST_LIMIT)
        .clamp(1, MAX_LIST_LIMIT);
    let offset = input.offset.unwrap_or(0);
    let terms = input
        .query
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let person = input
        .person
        .as_deref()
        .map(str::trim)
        .filter(|person| !person.is_empty())
        .map(str::to_lowercase);
    let filters = MeetingFilters::parse(
        input.from.as_deref(),
        input.to.as_deref(),
        input.folder_path.as_deref(),
    )?
    .with_extra_folders(pool)
    .await?;

    let mut matches = Vec::new();
    let mut skipped = 0u32;
    let mut scanned = 0usize;
    let mut capped = false;
    let mut sql_offset = 0i64;
    'scan: loop {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT s.id, s.title, s.kind, s.status, s.created_at, s.updated_at, s.started_at,
                    s.ended_at, s.series_id, s.folder_path
             FROM sessions AS s WHERE s.deleted_at IS NULL AND s.sensitive = 0",
        );
        for term in &terms {
            query.push(" AND (instr(lower(s.title), ");
            query.push_bind(term.clone());
            query.push(
                ") > 0 OR EXISTS (SELECT 1 FROM session_documents AS d
                   WHERE d.session_id = s.id AND d.deleted_at IS NULL
                   AND d.kind IN ('note', 'summary', 'template_output')
                   AND instr(lower(d.body), ",
            );
            query.push_bind(term.clone());
            query.push(
                ") > 0) OR EXISTS (SELECT 1 FROM transcripts AS t
                   WHERE t.session_id = s.id AND t.deleted_at IS NULL
                   AND instr(lower(t.words_json), ",
            );
            query.push_bind(term.clone());
            query.push(") > 0) OR ");
            push_person_match(&mut query, term);
            query.push(")");
        }
        if let Some(person) = &person {
            query.push(" AND ");
            push_person_match(&mut query, person);
        }
        filters.push(&mut query);
        query.push(
            " ORDER BY COALESCE(NULLIF(s.started_at, ''), s.created_at) DESC, s.created_at DESC, s.id DESC LIMIT ",
        );
        query.push_bind(CANDIDATE_BATCH);
        query.push(" OFFSET ");
        query.push_bind(sql_offset);
        let candidates = query
            .build_query_as::<anlg_db_app::SessionListItem>()
            .fetch_all(pool)
            .await
            .map_err(|source| Error::Database {
                action: "search meetings",
                source,
            })?;
        let exhausted = (candidates.len() as i64) < CANDIDATE_BATCH;
        sql_offset += candidates.len() as i64;
        for candidate in candidates {
            if scanned >= MAX_SCANNED_CANDIDATES {
                capped = true;
                break 'scan;
            }
            if skipped >= offset {
                scanned += 1;
            }
            let Some((matched_in, excerpt)) =
                verify(pool, &candidate, &terms, person.as_deref()).await?
            else {
                continue;
            };
            if skipped < offset {
                skipped += 1;
                continue;
            }
            matches.push(MeetingSearchResult {
                meeting: MeetingListItem::from(candidate),
                matched_in,
                excerpt,
            });
            if matches.len() > limit as usize {
                break 'scan;
            }
        }
        if exhausted {
            break;
        }
    }

    // An empty page cut short has nowhere to continue from, since `offset`
    // counts results.
    let has_more = matches.len() > limit as usize || (capped && !matches.is_empty());
    matches.truncate(limit as usize);
    Ok(MeetingSearchPage {
        pagination: pagination(offset, limit, matches.len(), None, has_more),
        meetings: matches,
    })
}

/// A participant (not the recording user) or a named transcript speaker whose
/// name or email contains `needle`.
fn push_person_match(query: &mut QueryBuilder<Sqlite>, needle: &str) {
    query.push(
        "(EXISTS (SELECT 1 FROM session_participants AS p
           LEFT JOIN humans AS h ON h.id = p.human_id AND h.deleted_at IS NULL
           WHERE p.session_id = s.id AND p.deleted_at IS NULL
           AND (p.human_id = '' OR p.human_id <> s.owner_user_id)
           AND (instr(lower(COALESCE(NULLIF(h.name, ''), p.display_name)), ",
    );
    query.push_bind(needle.to_string());
    query.push(") > 0 OR instr(lower(COALESCE(NULLIF(h.email, ''), p.email)), ");
    query.push_bind(needle.to_string());
    query.push(
        ") > 0)) OR EXISTS (SELECT 1 FROM transcripts AS st JOIN humans AS sh
           ON sh.deleted_at IS NULL AND sh.id <> '' AND sh.id <> s.owner_user_id
           AND instr(st.speaker_hints_json, sh.id) > 0
           WHERE st.session_id = s.id AND st.deleted_at IS NULL
           AND (instr(lower(sh.name), ",
    );
    query.push_bind(needle.to_string());
    query.push(") > 0 OR instr(lower(sh.email), ");
    query.push_bind(needle.to_string());
    query.push(") > 0)))");
}

/// Date and folder bounds on meetings aliased `s`.
pub(crate) struct MeetingFilters {
    from: Option<String>,
    to: Option<String>,
    folder_path: Option<String>,
    extra_folders: bool,
}

impl MeetingFilters {
    pub(crate) fn parse(
        from: Option<&str>,
        to: Option<&str>,
        folder_path: Option<&str>,
    ) -> Result<Self> {
        Ok(Self {
            from: from.map(|value| parse_bound(value, "from")).transpose()?,
            to: to.map(|value| parse_bound(value, "to")).transpose()?,
            folder_path: folder_path
                .map(|path| {
                    normalize_folder_path(path)
                        .ok_or_else(|| Error::Invalid(format!("invalid folder path '{path}'")))
                })
                .transpose()?
                .filter(|path| !path.is_empty()),
            extra_folders: false,
        })
    }

    /// Finds notes by the other folders they are in too, when the database
    /// has them.
    pub(crate) async fn with_extra_folders(mut self, pool: &SqlitePool) -> Result<Self> {
        self.extra_folders =
            anlg_db_app::has_session_extra_folders(pool)
                .await
                .map_err(|source| Error::Database {
                    action: "look up the folders",
                    source,
                })?;
        Ok(self)
    }

    pub(crate) fn push(&self, query: &mut QueryBuilder<Sqlite>) {
        if let Some(from) = &self.from {
            query.push(" AND COALESCE(NULLIF(s.started_at, ''), s.created_at) >= ");
            query.push_bind(from.clone());
        }
        if let Some(to) = &self.to {
            if to.len() == 10 {
                query.push(" AND COALESCE(NULLIF(s.started_at, ''), s.created_at) < date(");
                query.push_bind(to.clone());
                query.push(", '+1 day')");
            } else {
                query.push(" AND COALESCE(NULLIF(s.started_at, ''), s.created_at) <= ");
                query.push_bind(to.clone());
            }
        }
        if let Some(folder_path) = &self.folder_path {
            query.push(" AND (s.folder_path = ");
            query.push_bind(folder_path.clone());
            query.push(" OR substr(s.folder_path, 1, length(");
            query.push_bind(folder_path.clone());
            query.push(") + 1) = ");
            query.push_bind(format!("{folder_path}/"));
            if self.extra_folders {
                query.push(
                    " OR s.id IN (SELECT session_id FROM session_extra_folders WHERE folder_path = ",
                );
                query.push_bind(folder_path.clone());
                query.push(" OR substr(folder_path, 1, length(");
                query.push_bind(folder_path.clone());
                query.push(") + 1) = ");
                query.push_bind(format!("{folder_path}/"));
                query.push(")");
            }
            query.push(")");
        }
    }
}

fn parse_bound(value: &str, name: &str) -> Result<String> {
    let value = value.trim();
    let bytes = value.as_bytes();
    let is_date = bytes.len() >= 10
        && bytes[..10]
            .iter()
            .enumerate()
            .all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
    if !is_date || (bytes.len() > 10 && bytes[10] != b'T') {
        return Err(Error::Invalid(format!(
            "{name} must be a date such as 2026-11-30 or a time such as 2026-11-30T09:00:00Z"
        )));
    }
    Ok(value.to_string())
}

type Verified = Option<(Vec<String>, Option<String>)>;

/// Checks the candidate's readable text, since SQL matched raw JSON, and
/// records where the words were found.
async fn verify(
    pool: &SqlitePool,
    candidate: &anlg_db_app::SessionListItem,
    terms: &[String],
    person: Option<&str>,
) -> Result<Verified> {
    let mut matched_in = Vec::new();
    if person.is_some() {
        matched_in.push("people".to_string());
    }
    if terms.is_empty() {
        return Ok(Some((matched_in, None)));
    }
    let (documents, transcripts, participants) = tokio::try_join!(
        anlg_db_app::list_session_documents(pool, &candidate.id),
        anlg_db_app::list_session_transcripts(pool, &candidate.id),
        anlg_db_app::list_session_participants(pool, &candidate.id),
    )
    .map_err(|source| Error::Database {
        action: "search meeting content",
        source,
    })?;
    let mut note = Vec::new();
    let mut summary = Vec::new();
    for document in documents {
        let markdown = body_to_markdown(&document.body, &document.body_format);
        match document.kind.as_str() {
            "note" => note.push(markdown),
            "summary" | "template_output" => summary.push(markdown),
            _ => {}
        }
    }
    let owner = transcripts
        .iter()
        .map(|row| row.owner_user_id.clone())
        .find(|id| !id.is_empty());
    let transcripts = transcripts
        .into_iter()
        .map(crate::Transcript::from)
        .collect::<Vec<_>>();
    let transcript = transcripts
        .iter()
        .map(|transcript| transcript.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut people = participants
        .iter()
        .flat_map(|participant| [participant.display_name.clone(), participant.email.clone()])
        .collect::<Vec<_>>();
    people.extend(speaker_names(pool, &transcripts, owner.as_deref()).await?);
    let fields = [
        ("title", candidate.title.clone()),
        ("note", note.join("\n")),
        ("summary", summary.join("\n")),
        ("transcript", transcript),
        ("people", people.join("\n")),
    ];
    let lowered = fields
        .iter()
        .map(|(name, text)| (*name, text.to_lowercase()))
        .collect::<Vec<_>>();
    if !terms
        .iter()
        .all(|term| lowered.iter().any(|(_, text)| text.contains(term.as_str())))
    {
        return Ok(None);
    }
    for (name, text) in &lowered {
        if terms.iter().any(|term| text.contains(term.as_str()))
            && !matched_in.iter().any(|matched| matched == name)
        {
            matched_in.push(name.to_string());
        }
    }
    let excerpt = fields
        .iter()
        .filter(|(name, _)| *name != "title" && *name != "people")
        .find_map(|(_, text)| excerpt(text, &terms[0]));
    Ok(Some((matched_in, excerpt)))
}

async fn speaker_names(
    pool: &SqlitePool,
    transcripts: &[crate::Transcript],
    owner: Option<&str>,
) -> Result<Vec<String>> {
    let ids = crate::transcript_render::assigned_human_ids(transcripts)
        .into_iter()
        .filter(|id| Some(id.as_str()) != owner)
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT name, email FROM humans WHERE deleted_at IS NULL AND id IN (",
    );
    let mut separated = query.separated(", ");
    for id in &ids {
        separated.push_bind(id.clone());
    }
    separated.push_unseparated(")");
    Ok(query
        .build_query_as::<(String, String)>()
        .fetch_all(pool)
        .await
        .map_err(|source| Error::Database {
            action: "search meeting speakers",
            source,
        })?
        .into_iter()
        .flat_map(|(name, email)| [name, email])
        .collect())
}

fn excerpt(text: &str, term: &str) -> Option<String> {
    let lowered = text.to_lowercase();
    let found = lowered.find(term)?;
    // Lowercasing can change byte lengths; map the match back by characters.
    let start_char = lowered[..found].chars().count();
    let chars = text.chars().collect::<Vec<_>>();
    let from = start_char.saturating_sub(EXCERPT_CHARS);
    let until = (start_char + term.chars().count() + EXCERPT_CHARS).min(chars.len());
    let snippet = chars[from.min(chars.len())..until]
        .iter()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        "{}{snippet}{}",
        if from > 0 { "…" } else { "" },
        if until < chars.len() { "…" } else { "" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at, owner_user_id) VALUES
             ('budget', 'Weekly sync', '2026-03-02T10:00:00Z', 'me'),
             ('launch', 'Launch review', '2026-04-10T15:00:00Z', 'me'),
             ('other', 'Hiring', '2026-04-11T09:00:00Z', 'me');
             INSERT INTO session_documents (id, session_id, kind, body_format, body) VALUES
             ('budget', 'budget', 'note', 'prosemirror_json',
              '{\"type\":\"doc\",\"content\":[{\"type\":\"paragraph\",\"content\":[{\"type\":\"text\",\"text\":\"Agreed on the marketing budget\"}]}]}');
             INSERT INTO transcripts (id, session_id, owner_user_id, words_json, speaker_hints_json) VALUES
             ('t1', 'launch', 'me', '[{\"text\":\"We\"},{\"text\":\"ship\"},{\"text\":\"Friday\"}]',
              '[{\"type\":\"user_speaker_assignment\",\"value\":{\"human_id\":\"maria\"}}]');
             INSERT INTO humans (id, name, email) VALUES ('maria', 'Maria Souza', 'maria@example.com'),
               ('me', 'Myself', 'me@example.com');
             INSERT INTO session_participants (id, session_id, human_id, display_name) VALUES
             ('p1', 'other', 'joao', 'João Lima'), ('p2', 'budget', 'me', 'Myself');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db
    }

    async fn ids(db: &anlg_db_core::Db, input: SearchMeetingsInput) -> Vec<String> {
        search_meetings(db.pool(), input)
            .await
            .unwrap()
            .meetings
            .into_iter()
            .map(|result| result.meeting.id)
            .collect()
    }

    #[tokio::test]
    async fn finds_meetings_by_content_person_and_date() {
        let db = database().await;

        let page = search_meetings(
            db.pool(),
            SearchMeetingsInput {
                query: Some("MARKETING budget".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(page.meetings.len(), 1);
        assert_eq!(page.meetings[0].meeting.id, "budget");
        assert_eq!(page.meetings[0].matched_in, ["note"]);
        assert_eq!(
            page.meetings[0].excerpt.as_deref(),
            Some("Agreed on the marketing budget")
        );

        let query = |query: &str| SearchMeetingsInput {
            query: Some(query.into()),
            ..Default::default()
        };
        assert_eq!(ids(&db, query("friday")).await, ["launch"]);
        // Words in the stored JSON that aren't text don't match.
        assert!(ids(&db, query("paragraph")).await.is_empty());

        let person = |person: &str| SearchMeetingsInput {
            person: Some(person.into()),
            ..Default::default()
        };
        assert_eq!(ids(&db, person("maria")).await, ["launch"]);
        assert_eq!(ids(&db, person("joão")).await, ["other"]);
        // The recording user is not a person to search for.
        assert!(ids(&db, person("myself")).await.is_empty());

        let dates = SearchMeetingsInput {
            from: Some("2026-04-01".into()),
            to: Some("2026-04-10".into()),
            ..Default::default()
        };
        assert_eq!(ids(&db, dates).await, ["launch"]);
        assert!(
            search_meetings(
                db.pool(),
                SearchMeetingsInput {
                    from: Some("last week".into()),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn a_page_cut_short_by_the_scan_cap_leads_to_the_next_one() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        // Decoys match "paragraph" only in their raw JSON, so each is scanned
        // and dropped; one real match sits on each side of them.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO sessions (id, title, started_at) VALUES
             ('newest', 'Paragraph A', '2026-05-01T00:00:00Z'),
             ('oldest', 'Paragraph B', '2026-01-01T00:00:00Z');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {decoys})
             INSERT INTO sessions (id, title, started_at)
             SELECT 'decoy-' || i, 'Decoy', '2026-03-01T00:00:00Z' FROM n;
             INSERT INTO session_documents (id, session_id, kind, body_format, body)
             SELECT id, id, 'note', 'prosemirror_json',
                    '{{\"type\":\"doc\",\"content\":[{{\"type\":\"paragraph\"}}]}}'
             FROM sessions WHERE id LIKE 'decoy-%';",
            decoys = MAX_SCANNED_CANDIDATES - 1,
        )))
        .execute(db.pool())
        .await
        .unwrap();
        let page = |offset| SearchMeetingsInput {
            query: Some("paragraph".into()),
            limit: Some(1),
            offset: Some(offset),
            ..Default::default()
        };

        let first = search_meetings(db.pool(), page(0)).await.unwrap();
        assert_eq!(first.meetings[0].meeting.id, "newest");
        assert_eq!(first.pagination.next_offset, Some(1));
        assert_eq!(ids(&db, page(1)).await, ["oldest"]);
    }
}
