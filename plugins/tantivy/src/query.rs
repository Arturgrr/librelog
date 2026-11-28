use std::ops::Bound;

use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, FuzzyTermQuery, Occur, PhraseQuery, Query, QueryParser,
    RangeQuery,
};
use tantivy::schema::Field;
use tantivy::{DateTime, Index, Term};

use crate::schema::SchemaFields;
use crate::{CreatedAtFilter, SearchAlias, SearchOptions, SearchRequest};

/// Most alternative queries one search runs besides the query as typed.
const MAX_ALIAS_VARIANTS: usize = 32;

fn to_date_time(timestamp_millis: i64) -> DateTime {
    DateTime::from_timestamp_millis(timestamp_millis)
}

fn date_term(field: Field, timestamp_millis: i64) -> Term {
    Term::from_field_date(field, to_date_time(timestamp_millis))
}

pub fn build_created_at_range_query(
    field: Field,
    filter: &CreatedAtFilter,
) -> Option<Box<dyn Query>> {
    if let Some(eq) = filter.eq {
        Some(Box::new(RangeQuery::new(
            Bound::Included(date_term(field, eq)),
            Bound::Included(date_term(field, eq)),
        )))
    } else {
        let lower = match (filter.gte, filter.gt) {
            (Some(gte), _) => Bound::Included(date_term(field, gte)),
            (None, Some(gt)) => Bound::Excluded(date_term(field, gt)),
            (None, None) => Bound::Unbounded,
        };
        let upper = match (filter.lte, filter.lt) {
            (Some(lte), _) => Bound::Included(date_term(field, lte)),
            (None, Some(lt)) => Bound::Excluded(date_term(field, lt)),
            (None, None) => Bound::Unbounded,
        };

        if matches!(lower, Bound::Unbounded) && matches!(upper, Bound::Unbounded) {
            return None;
        }

        Some(Box::new(RangeQuery::new(lower, upper)))
    }
}

fn parse_query_parts(query: &str) -> (Vec<&str>, Vec<&str>) {
    let mut phrases = Vec::new();
    let mut regular_terms = Vec::new();
    let mut in_quote = false;
    let mut quote_start = 0;
    let mut current_start = 0;

    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '"' {
            if in_quote {
                let phrase = &query[quote_start..i];
                if !phrase.trim().is_empty() {
                    phrases.push(phrase.trim());
                }
                in_quote = false;
                current_start = i + 1;
            } else {
                let before = &query[current_start..i];
                for term in before.split_whitespace() {
                    if !term.is_empty() {
                        regular_terms.push(term);
                    }
                }
                in_quote = true;
                quote_start = i + 1;
            }
        }
        i += 1;
    }

    if in_quote {
        let phrase = &query[quote_start..];
        if !phrase.trim().is_empty() {
            phrases.push(phrase.trim());
        }
    } else {
        let remaining = &query[current_start..];
        for term in remaining.split_whitespace() {
            if !term.is_empty() {
                regular_terms.push(term);
            }
        }
    }

    (phrases, regular_terms)
}

pub(crate) fn build_text_query(
    index: &Index,
    fields: &SchemaFields,
    query: &str,
    options: &SearchOptions,
) -> Result<Box<dyn Query>, crate::Error> {
    let use_fuzzy = options.fuzzy.unwrap_or(false);
    let phrase_slop = options.phrase_slop.unwrap_or(0);
    let has_query = !query.trim().is_empty();

    // Title boost factor (3x) to match Orama's title:3, content:1 behavior
    const TITLE_BOOST: f32 = 3.0;

    let text_query: Box<dyn Query> = if !has_query {
        Box::new(AllQuery)
    } else if use_fuzzy {
        let distance = options.distance.unwrap_or(1);

        // Parse query to extract phrases (quoted) and regular terms
        let (phrases, regular_terms) = parse_query_parts(query);

        let mut term_queries: Vec<(Occur, Box<dyn Query>)> = Vec::new();

        // Handle quoted phrases with PhraseQuery
        for phrase in phrases {
            let words: Vec<&str> = phrase.split_whitespace().collect();
            if words.len() > 1 {
                // Create phrase query for title field
                let title_terms: Vec<Term> = words
                    .iter()
                    .map(|w| Term::from_field_text(fields.title, w))
                    .collect();
                let mut title_phrase = PhraseQuery::new(title_terms);
                title_phrase.set_slop(phrase_slop);

                // Create phrase query for content field
                let content_terms: Vec<Term> = words
                    .iter()
                    .map(|w| Term::from_field_text(fields.content, w))
                    .collect();
                let mut content_phrase = PhraseQuery::new(content_terms);
                content_phrase.set_slop(phrase_slop);

                // Boost title matches by 3x
                let boosted_title: Box<dyn Query> =
                    Box::new(BoostQuery::new(Box::new(title_phrase), TITLE_BOOST));
                let content_query: Box<dyn Query> = Box::new(content_phrase);

                // Phrase must match in at least one field (title OR content)
                let phrase_field_query = BooleanQuery::new(vec![
                    (Occur::Should, boosted_title),
                    (Occur::Should, content_query),
                ]);

                term_queries.push((Occur::Must, Box::new(phrase_field_query)));
            } else if !words.is_empty() {
                // Single word "phrase" - treat as regular term
                let word = words[0];
                let title_fuzzy =
                    FuzzyTermQuery::new(Term::from_field_text(fields.title, word), distance, true);
                let content_fuzzy = FuzzyTermQuery::new(
                    Term::from_field_text(fields.content, word),
                    distance,
                    true,
                );

                let boosted_title: Box<dyn Query> =
                    Box::new(BoostQuery::new(Box::new(title_fuzzy), TITLE_BOOST));
                let content_query: Box<dyn Query> = Box::new(content_fuzzy);

                let term_field_query = BooleanQuery::new(vec![
                    (Occur::Should, boosted_title),
                    (Occur::Should, content_query),
                ]);

                term_queries.push((Occur::Must, Box::new(term_field_query)));
            }
        }

        // Handle regular (unquoted) terms with fuzzy matching
        for term in regular_terms {
            let title_fuzzy =
                FuzzyTermQuery::new(Term::from_field_text(fields.title, term), distance, true);
            let content_fuzzy =
                FuzzyTermQuery::new(Term::from_field_text(fields.content, term), distance, true);

            // Boost title matches by 3x
            let boosted_title: Box<dyn Query> =
                Box::new(BoostQuery::new(Box::new(title_fuzzy), TITLE_BOOST));
            let content_query: Box<dyn Query> = Box::new(content_fuzzy);

            // Each term must match in at least one field (title OR content)
            let term_field_query = BooleanQuery::new(vec![
                (Occur::Should, boosted_title),
                (Occur::Should, content_query),
            ]);

            // All terms must be present (Must for each term)
            term_queries.push((Occur::Must, Box::new(term_field_query)));
        }

        Box::new(BooleanQuery::new(term_queries))
    } else {
        let query_parser = QueryParser::for_index(index, vec![fields.title, fields.content]);
        query_parser.parse_query(query)?
    };
    Ok(text_query)
}

/// The request's text query, also matching where an alias's term is written as one of its
/// alternatives: "Arturgrr" finds a transcript that says "arthur gr".
pub(crate) fn build_search_query(
    index: &Index,
    fields: &SchemaFields,
    request: &SearchRequest,
) -> Result<Box<dyn Query>, crate::Error> {
    let typed = build_text_query(index, fields, &request.query, &request.options)?;
    let variants = alias_variants(&request.query, &request.aliases);
    if variants.is_empty() {
        return Ok(typed);
    }
    let mut clauses = vec![(Occur::Should, typed)];
    for variant in variants {
        if let Ok(query) = build_text_query(index, fields, &variant, &request.options) {
            clauses.push((Occur::Should, query));
        }
    }
    Ok(Box::new(BooleanQuery::new(clauses)))
}

/// `query` once per alternative of each alias whose term it says, whole words in any case and
/// outside quotes, with the term swapped for the alternative as a quoted phrase.
fn alias_variants(query: &str, aliases: &[SearchAlias]) -> Vec<String> {
    let mut variants = Vec::new();
    for alias in aliases {
        let term = alias.term.trim();
        if term.is_empty() {
            continue;
        }
        let spans = term_spans(query, term);
        if spans.is_empty() {
            continue;
        }
        for alternative in &alias.alternatives {
            let alternative = alternative
                .split(|c: char| c.is_whitespace() || c == '"' || c == '\\')
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if alternative.is_empty() || alternative.to_lowercase() == term.to_lowercase() {
                continue;
            }
            let mut variant = String::with_capacity(query.len() + alternative.len());
            let mut last = 0;
            for &(start, end) in &spans {
                variant.push_str(&query[last..start]);
                variant.push('"');
                variant.push_str(&alternative);
                variant.push('"');
                last = end;
            }
            variant.push_str(&query[last..]);
            variants.push(variant);
            if variants.len() == MAX_ALIAS_VARIANTS {
                return variants;
            }
        }
    }
    variants
}

/// Byte ranges where `query` says `term` as whole words, in any case, outside quotes.
fn term_spans(query: &str, term: &str) -> Vec<(usize, usize)> {
    let term: Vec<char> = term.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<(usize, char)> = query.char_indices().collect();
    let mut spans = Vec::new();
    let mut quoted = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if c == '"' {
            quoted = !quoted;
        } else if !quoted
            && (i == 0 || !chars[i - 1].1.is_alphanumeric())
            && let Some(len) = lowercase_prefix(&chars[i..], &term)
            && chars
                .get(i + len)
                .is_none_or(|(_, next)| !next.is_alphanumeric())
        {
            let end = chars.get(i + len).map_or(query.len(), |(byte, _)| *byte);
            spans.push((chars[i].0, end));
            i += len;
            continue;
        }
        i += 1;
    }
    spans
}

/// How many of `chars` spell `term` (already lowercase) once lowercased.
fn lowercase_prefix(chars: &[(usize, char)], term: &[char]) -> Option<usize> {
    let mut matched = 0;
    let mut used = 0;
    while matched < term.len() {
        let (_, c) = chars.get(used)?;
        for lower in c.to_lowercase() {
            if term.get(matched) != Some(&lower) {
                return None;
            }
            matched += 1;
        }
        used += 1;
    }
    Some(used)
}

#[cfg(test)]
mod tests {
    use tantivy::collector::Count;
    use tantivy::collector::TopDocs;
    use tantivy::query::{BooleanQuery, Occur, QueryParser};
    use tantivy::schema::{DateOptions, DateTimePrecision, FAST, STORED, STRING, Schema};
    use tantivy::{Index, TantivyDocument};

    use super::*;

    fn search_count(filter: CreatedAtFilter) -> usize {
        let mut schema_builder = Schema::builder();
        let created_at = schema_builder.add_date_field(
            "created_at",
            DateOptions::from(FAST | STORED).set_precision(DateTimePrecision::Milliseconds),
        );
        let schema = schema_builder.build();
        let index = Index::create_in_ram(schema);
        let mut writer = index.writer(20_000_000).unwrap();

        for timestamp in [100_i64, 101, 250, 251] {
            let mut doc = TantivyDocument::new();
            doc.add_date(created_at, DateTime::from_timestamp_millis(timestamp));
            writer.add_document(doc).unwrap();
        }

        writer.commit().unwrap();

        let reader = index.reader().unwrap();
        let searcher = reader.searcher();
        let query = build_created_at_range_query(created_at, &filter).unwrap();

        searcher.search(&*query, &Count).unwrap()
    }

    #[test]
    fn build_created_at_range_query_applies_each_bound() {
        for (filter, expected) in [
            (
                CreatedAtFilter {
                    eq: Some(101),
                    ..Default::default()
                },
                1,
            ),
            (
                CreatedAtFilter {
                    gt: Some(100),
                    lte: Some(250),
                    ..Default::default()
                },
                2,
            ),
            (
                CreatedAtFilter {
                    gte: Some(250),
                    ..Default::default()
                },
                2,
            ),
            (
                CreatedAtFilter {
                    lt: Some(250),
                    ..Default::default()
                },
                2,
            ),
        ] {
            assert_eq!(
                search_count(filter.clone()),
                expected,
                "unexpected count for filter {filter:?}"
            );
        }
    }

    #[test]
    fn build_created_at_range_query_filters_text_search_results() {
        let mut schema_builder = Schema::builder();
        let title = schema_builder.add_text_field("title", STRING | STORED);
        let created_at = schema_builder.add_date_field(
            "created_at",
            DateOptions::from(FAST | STORED).set_precision(DateTimePrecision::Milliseconds),
        );
        let schema = schema_builder.build();
        let index = Index::create_in_ram(schema);
        let mut writer = index.writer(20_000_000).unwrap();

        for (title_value, timestamp) in [
            ("meeting", 100_i64),
            ("meeting", 200_i64),
            ("note", 200_i64),
        ] {
            let mut doc = TantivyDocument::new();
            doc.add_text(title, title_value);
            doc.add_date(created_at, DateTime::from_timestamp_millis(timestamp));
            writer.add_document(doc).unwrap();
        }

        writer.commit().unwrap();

        let reader = index.reader().unwrap();
        let searcher = reader.searcher();
        let text_query = QueryParser::for_index(&index, vec![title])
            .parse_query("meeting")
            .unwrap();
        let date_query = build_created_at_range_query(
            created_at,
            &CreatedAtFilter {
                gte: Some(150),
                lte: Some(250),
                ..Default::default()
            },
        )
        .unwrap();

        let combined_query =
            BooleanQuery::new(vec![(Occur::Must, text_query), (Occur::Must, date_query)]);
        let hits = searcher
            .search(&combined_query, &TopDocs::with_limit(10))
            .unwrap();

        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn a_term_also_finds_its_misheard_spellings_but_only_where_the_query_says_it() {
        let index = Index::create_in_ram(crate::schema::build_schema());
        crate::tokenizer::register_tokenizers(&index);
        let fields = crate::schema::get_fields(&index.schema());
        let mut writer = index.writer(20_000_000).unwrap();
        for content in [
            "Weekly sync: arthur gr shared the roadmap",
            "Lunch order for the team",
        ] {
            let mut doc = TantivyDocument::new();
            doc.add_text(fields.title, "Meeting");
            doc.add_text(fields.content, content);
            writer.add_document(doc).unwrap();
        }
        writer.commit().unwrap();
        let searcher = index.reader().unwrap().searcher();
        let count = |query: &str, aliases: Vec<SearchAlias>| {
            let request = SearchRequest {
                query: query.into(),
                collection: None,
                filters: Default::default(),
                limit: 10,
                options: Default::default(),
                aliases,
            };
            let query = build_search_query(&index, &fields, &request).unwrap();
            searcher.search(&*query, &Count).unwrap()
        };
        let arturgrr = || {
            vec![SearchAlias {
                term: "Arturgrr".into(),
                alternatives: vec!["arthur gr".into()],
            }]
        };

        assert_eq!(count("Arturgrr", vec![]), 0);
        assert_eq!(count("arturgrr", arturgrr()), 1);
        assert_eq!(count("\"arturgrr\"", arturgrr()), 0);
        assert_eq!(count("Arturgrrs", arturgrr()), 0);
    }
}
