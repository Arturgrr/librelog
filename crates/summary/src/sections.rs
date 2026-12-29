use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use anlg_template_app::TemplateSection;
use regex::Regex;
use serde_json::Value;

use crate::{levenshtein, trim_js};

/// The section headings of a meeting's memo and what is known about the
/// template they came from.
pub struct MemoHeadings<'a> {
    pub headings: &'a [String],
    /// The template's titles when it was applied to the memo.
    pub applied: Option<&'a [String]>,
    /// The template was saved after the memo's headings last changed.
    pub prefer_template: bool,
    pub template_missing: bool,
}

/// The titles of the document's level 2 headings.
pub fn section_headings(document: &Value) -> Vec<String> {
    children(document)
        .iter()
        .filter(|node| is_heading(node, 2))
        .map(|node| trim_js(&collect_text(node)).to_owned())
        .filter(|title| !title.is_empty())
        .collect()
}

/// The sections a summary should have, given the memo's headings and the
/// template as it is now. Empty when the memo has no headings.
pub fn memo_sections(memo: MemoHeadings, template: &[TemplateSection]) -> Vec<TemplateSection> {
    if memo.headings.is_empty() {
        return Vec::new();
    }
    if memo.template_missing {
        return memo
            .headings
            .iter()
            .map(|title| section(title, None))
            .collect();
    }

    let merge = Merge::new(memo.headings, template);
    match memo.applied {
        Some(applied) => merge.with_applied(applied, memo.prefer_template),
        None if memo.prefer_template => merge.into_template(),
        None => merge.into_memo(),
    }
}

pub(crate) fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn is_heading(node: &Value, level: u8) -> bool {
    node["type"] == "heading" && node["attrs"]["level"].as_f64() == Some(f64::from(level))
}

fn collect_text(node: &Value) -> String {
    let own = node["text"].as_str().unwrap_or_default().to_owned();
    children(node)
        .iter()
        .map(collect_text)
        .fold(own, |text, child| text + &child)
}

fn section(title: &str, description: Option<&str>) -> TemplateSection {
    TemplateSection {
        title: title.to_owned(),
        description: Some(description.unwrap_or_default().to_owned()),
    }
}

fn described(live: &TemplateSection) -> TemplateSection {
    section(&live.title, live.description.as_deref())
}

struct Merge<'a> {
    headings: &'a [String],
    template: &'a [TemplateSection],
    live_titles: Vec<&'a str>,
    memo_set: HashSet<&'a str>,
    live_by_title: HashMap<&'a str, &'a TemplateSection>,
}

impl<'a> Merge<'a> {
    fn new(headings: &'a [String], template: &'a [TemplateSection]) -> Self {
        Self {
            headings,
            template,
            live_titles: template.iter().map(|s| trim_js(&s.title)).collect(),
            memo_set: headings.iter().map(String::as_str).collect(),
            live_by_title: template.iter().map(|s| (trim_js(&s.title), s)).collect(),
        }
    }

    fn is_live(&self, title: &str) -> bool {
        self.live_by_title.contains_key(title)
    }

    fn is_shared(&self, title: &str) -> bool {
        self.memo_set.contains(title) && self.is_live(title)
    }

    fn description(&self, title: &str) -> Option<&'a str> {
        self.live_by_title.get(title)?.description.as_deref()
    }

    fn template_sections(&self) -> Vec<TemplateSection> {
        self.template.iter().map(described).collect()
    }

    fn unmatched_memo(&self) -> Vec<usize> {
        (0..self.headings.len())
            .filter(|index| !self.is_live(&self.headings[*index]))
            .collect()
    }

    fn unmatched_live(&self) -> Vec<usize> {
        (0..self.live_titles.len())
            .filter(|index| !self.memo_set.contains(self.live_titles[*index]))
            .collect()
    }

    fn with_applied(self, applied: &[String], prefer_template: bool) -> Vec<TemplateSection> {
        let same_titles = self.headings.len() == self.template.len()
            && self.headings.iter().all(|title| self.is_live(title))
            && self
                .live_titles
                .iter()
                .all(|title| self.memo_set.contains(title));
        if same_titles {
            // When both sides reordered the applied titles, the later edit wins.
            let memo_changed = self.headings != applied;
            let template_changed = self.live_titles != applied;
            return if !memo_changed || (prefer_template && template_changed) {
                self.template_sections()
            } else {
                self.headings
                    .iter()
                    .map(|title| section(title, self.description(title)))
                    .collect()
            };
        }

        let applied_set = applied.iter().map(String::as_str).collect::<HashSet<_>>();
        let renames = self.renames_since(applied, &applied_set);
        let mut renamed = HashSet::new();
        let mut result = Vec::new();
        for (title, live) in self.live_titles.iter().zip(self.template) {
            if self.memo_set.contains(title) {
                result.push(described(live));
            } else if let Some(index) = renames.get(title) {
                result.push(section(&self.headings[*index], live.description.as_deref()));
                renamed.insert(*index);
            } else if !applied_set.contains(title) {
                result.push(described(live));
            }
        }
        for (index, title) in self.headings.iter().enumerate() {
            let is_addition = !self.is_live(title) && !applied_set.contains(title.as_str());
            if is_addition && !renamed.contains(&index) {
                result.push(section(title, None));
            }
        }
        result
    }

    /// The applied titles the memo renamed, with the index of the new heading.
    /// Between two headings both sides share, as many new headings as missing
    /// titles are renames in order. A title the template changed too stands
    /// for itself instead.
    fn renames_since<'b>(
        &self,
        applied: &'b [String],
        applied_set: &HashSet<&str>,
    ) -> HashMap<&'b str, usize> {
        let mut renames = HashMap::new();
        for (memo_gap, applied_gap) in heading_gaps(self.headings, applied) {
            let added = memo_gap
                .filter(|index| {
                    let title = self.headings[*index].as_str();
                    !self.is_live(title) && !applied_set.contains(title)
                })
                .collect::<Vec<_>>();
            let missing = applied[applied_gap]
                .iter()
                .map(String::as_str)
                .filter(|title| !self.memo_set.contains(title))
                .collect::<Vec<_>>();
            if added.len() == missing.len() {
                renames.extend(
                    missing
                        .into_iter()
                        .zip(added)
                        .filter(|(title, _)| self.is_live(title)),
                );
            }
        }
        renames
    }

    /// The template changed last: its sections, then the headings only the
    /// memo has, except those that look like the old name of a section.
    fn into_template(self) -> Vec<TemplateSection> {
        let unmatched = self
            .unmatched_live()
            .into_iter()
            .map(|index| self.live_titles[index])
            .collect::<Vec<_>>();
        let mut result = self.template_sections();
        result.extend(
            self.headings
                .iter()
                .filter(|title| !self.is_live(title) && !looks_like_rename(title, &unmatched))
                .map(|title| section(title, None)),
        );
        result
    }

    /// The memo changed last: its headings in its order, with the sections it
    /// seems never to have had put after the heading they follow.
    fn into_memo(self) -> Vec<TemplateSection> {
        let unmatched_memo = self.unmatched_memo();
        let unmatched_live = self.unmatched_live();
        if unmatched_memo == unmatched_live {
            return self.with_renames_in_place();
        }
        if unmatched_memo.is_empty() {
            return self
                .headings
                .iter()
                .map(|title| section(title, self.description(title)))
                .collect();
        }

        let renames = self.renames_between_shared(&unmatched_memo, &unmatched_live);
        let mut result = self
            .headings
            .iter()
            .enumerate()
            .map(|(index, title)| {
                let renamed = || self.template[*renames.get(&index)?].description.as_deref();
                section(title, self.description(title).or_else(renamed))
            })
            .collect::<Vec<_>>();

        let renamed = renames.into_values().collect::<HashSet<_>>();
        let mut additions = unmatched_live
            .into_iter()
            .filter(|index| !renamed.contains(index))
            .map(|index| (self.position_after_shared(index), index))
            .collect::<Vec<_>>();
        additions.sort_unstable();
        for (position, index) in additions.into_iter().rev() {
            result.insert(position, described(&self.template[index]));
        }
        result
    }

    fn with_renames_in_place(self) -> Vec<TemplateSection> {
        let same_length = self.headings.len() == self.template.len();
        self.headings
            .iter()
            .enumerate()
            .map(|(index, title)| {
                let in_place = || {
                    let live = self.template.get(index).filter(|_| same_length)?;
                    live.description.as_deref()
                };
                section(title, self.description(title).or_else(in_place))
            })
            .collect()
    }

    /// Memo headings paired with the only template section missing between the
    /// same two shared headings.
    fn renames_between_shared(&self, memo: &[usize], live: &[usize]) -> HashMap<usize, usize> {
        let headings = self.headings.iter().map(String::as_str).collect::<Vec<_>>();
        let live_gaps = self.group_by_gap(&self.live_titles, live);
        self.group_by_gap(&headings, memo)
            .into_iter()
            .filter_map(
                |(gap, added)| match (&added[..], &live_gaps.get(&gap)?[..]) {
                    ([added], [missing]) => Some((*added, *missing)),
                    _ => None,
                },
            )
            .collect()
    }

    fn group_by_gap<'t>(
        &self,
        titles: &[&'t str],
        indexes: &[usize],
    ) -> HashMap<(Option<&'t str>, Option<&'t str>), Vec<usize>> {
        let mut groups = HashMap::<_, Vec<usize>>::new();
        for index in indexes {
            let is_shared = |title: &&&str| self.is_shared(title);
            let before = titles[..*index].iter().rev().find(is_shared).copied();
            let after = titles[index + 1..].iter().find(is_shared).copied();
            groups.entry((before, after)).or_default().push(*index);
        }
        groups
    }

    fn position_after_shared(&self, live_index: usize) -> usize {
        self.live_titles[..live_index]
            .iter()
            .rev()
            .find(|title| self.is_shared(title))
            .and_then(|title| self.headings.iter().position(|heading| heading == title))
            .map_or(0, |position| position + 1)
    }
}

type Gap = (std::ops::Range<usize>, std::ops::Range<usize>);

/// The stretches of both lists between the headings of their longest common
/// subsequence.
fn heading_gaps(memo: &[String], base: &[String]) -> Vec<Gap> {
    let mut lengths = vec![vec![0_usize; base.len() + 1]; memo.len() + 1];
    for i in (0..memo.len()).rev() {
        for j in (0..base.len()).rev() {
            lengths[i][j] = if memo[i] == base[j] {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }

    let mut gaps = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut memo_start, mut base_start) = (0, 0);
    while i < memo.len() && j < base.len() {
        if memo[i] == base[j] {
            gaps.push((memo_start..i, base_start..j));
            i += 1;
            j += 1;
            (memo_start, base_start) = (i, j);
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    gaps.push((memo_start..memo.len(), base_start..base.len()));
    gaps
}

/// Whether a heading differs from one of the titles only by a few added
/// characters. Similarity is a hint, not proof, of a rename, so swapped words
/// ("Hiring" and "Firing") stay apart.
fn looks_like_rename(title: &str, live_titles: &[&str]) -> bool {
    let title = normalize_title(title);
    live_titles.iter().any(|live| {
        let live = normalize_title(live);
        let (title_length, live_length) = (title.chars().count(), live.chars().count());
        let (shorter, longer) = if title_length <= live_length {
            (&title, &live)
        } else {
            (&live, &title)
        };
        !shorter.is_empty()
            && levenshtein(&title, &live) <= title_length.min(live_length) / 4
            && is_subsequence(shorter, longer)
    })
}

fn is_subsequence(shorter: &str, longer: &str) -> bool {
    let mut longer = longer.chars();
    shorter.chars().all(|c| longer.any(|other| other == c))
}

fn normalize_title(title: &str) -> String {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX
        .get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").expect("title regex is valid"))
        .replace_all(&title.to_lowercase(), "")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Case<'a> {
        memo: &'a [&'a str],
        applied: Option<&'a [&'a str]>,
        prefer_template: bool,
        template: &'a [(&'a str, &'a str)],
    }

    impl Case<'_> {
        fn sections(&self) -> Vec<(String, String)> {
            let owned = |titles: &[&str]| titles.iter().map(|t| t.to_string()).collect::<Vec<_>>();
            let headings = owned(self.memo);
            let applied = self.applied.map(owned);
            let template = self
                .template
                .iter()
                .map(|(title, description)| section(title, Some(description)))
                .collect::<Vec<_>>();
            pairs(memo_sections(
                MemoHeadings {
                    headings: &headings,
                    applied: applied.as_deref(),
                    prefer_template: self.prefer_template,
                    template_missing: false,
                },
                &template,
            ))
        }

        fn titles(&self) -> Vec<String> {
            self.sections()
                .into_iter()
                .map(|(title, _)| title)
                .collect()
        }
    }

    fn pairs(sections: Vec<TemplateSection>) -> Vec<(String, String)> {
        sections
            .into_iter()
            .map(|section| (section.title, section.description.unwrap()))
            .collect()
    }

    fn expected(sections: &[(&str, &str)]) -> Vec<(String, String)> {
        sections
            .iter()
            .map(|(title, description)| (title.to_string(), description.to_string()))
            .collect()
    }

    const ONE_ON_ONE: &[(&str, &str)] = &[("Updates", "Recent"), ("Action Items", "Follow-ups")];
    const GROWN: &[(&str, &str)] = &[
        ("TL;DR", "Overview"),
        ("Updates", "Recent"),
        ("Action Items", "Follow-ups"),
    ];
    const APPLIED: Option<&[&str]> = Some(&["Updates", "Action Items"]);

    #[test]
    fn reads_the_level_two_headings_that_have_text() {
        let heading = |level: u8, texts: &[&str]| {
            let content = texts
                .iter()
                .map(|text| json!({ "type": "text", "text": text }));
            json!({ "type": "heading", "attrs": { "level": level }, "content": content.collect::<Vec<_>>() })
        };
        let document = json!({ "type": "doc", "content": [
            heading(1, &["Title"]),
            heading(2, &[" Next ", "Steps "]),
            { "type": "paragraph" },
            heading(2, &[" "]),
            heading(3, &["Detail"]),
        ] });
        assert_eq!(section_headings(&document), ["Next Steps"]);
        assert!(section_headings(&json!({ "type": "doc" })).is_empty());
    }

    #[test]
    fn a_memo_without_headings_asks_for_no_sections() {
        let case = Case {
            memo: &[],
            applied: None,
            prefer_template: false,
            template: ONE_ON_ONE,
        };
        assert!(case.sections().is_empty());
    }

    #[test]
    fn a_missing_template_leaves_the_memo_headings() {
        let headings = ["Updates".to_owned(), "Action Items".to_owned()];
        let sections = memo_sections(
            MemoHeadings {
                headings: &headings,
                applied: Some(&headings),
                prefer_template: false,
                template_missing: true,
            },
            &[],
        );
        assert_eq!(
            pairs(sections),
            expected(&[("Updates", ""), ("Action Items", "")])
        );
    }

    #[test]
    fn a_newer_memo_keeps_its_renames_order_and_deletions() {
        for (memo, sections) in [
            (
                &["Updates", "Next Steps"][..],
                &[("Updates", "Recent"), ("Next Steps", "Follow-ups")][..],
            ),
            (
                &["Custom", "Updates", "Next Steps"],
                &[
                    ("Custom", ""),
                    ("Updates", "Recent"),
                    ("Next Steps", "Follow-ups"),
                ],
            ),
            (
                &["Action Items", "Updates", "Custom"],
                &[
                    ("Action Items", "Follow-ups"),
                    ("Updates", "Recent"),
                    ("Custom", ""),
                ],
            ),
            (&["Updates"], &[("Updates", "Recent")]),
        ] {
            let case = Case {
                memo,
                applied: None,
                prefer_template: false,
                template: ONE_ON_ONE,
            };
            assert_eq!(case.sections(), expected(sections), "{memo:?}");
        }
    }

    #[test]
    fn a_newer_memo_gains_the_sections_it_never_had() {
        let case = Case {
            memo: &["Updates", "Action Items", "Custom"],
            applied: None,
            prefer_template: false,
            template: GROWN,
        };
        assert_eq!(
            case.titles(),
            ["TL;DR", "Updates", "Action Items", "Custom"]
        );
    }

    #[test]
    fn a_newer_template_keeps_its_sections_and_the_headings_only_the_memo_has() {
        for (memo, template, titles) in [
            (
                &["Updates", "Action Items"][..],
                GROWN,
                &["TL;DR", "Updates", "Action Items"][..],
            ),
            (
                &["Action Items", "Updates"],
                ONE_ON_ONE,
                &["Updates", "Action Items"],
            ),
            (
                &["Updates", "Next Steps"],
                GROWN,
                &["TL;DR", "Updates", "Action Items", "Next Steps"],
            ),
            (
                &["Custom", "Updates", "Action Items"],
                GROWN,
                &["TL;DR", "Updates", "Action Items", "Custom"],
            ),
        ] {
            let case = Case {
                memo,
                applied: None,
                prefer_template: true,
                template,
            };
            assert_eq!(case.titles(), titles, "{memo:?}");
        }
    }

    #[test]
    fn a_newer_template_drops_only_the_old_names_of_its_sections() {
        for (memo, template, titles) in [
            (
                &["Goal", "To-dos"][..],
                &["TL;DR", "Goal", "To do"][..],
                &["TL;DR", "Goal", "To do"][..],
            ),
            (
                &["업데이트", "할일 목록"],
                &["업데이트", "할 일 목록"],
                &["업데이트", "할 일 목록"],
            ),
            (
                &["Updates", "Tasks", "Risks"],
                &["Updates", "Tasks"],
                &["Updates", "Tasks", "Risks"],
            ),
            (
                &["Development", "Deployment"],
                &["Development"],
                &["Development", "Deployment"],
            ),
            (
                &["Updates", "Hiring"],
                &["Updates", "Firing"],
                &["Updates", "Firing", "Hiring"],
            ),
        ] {
            let template = template
                .iter()
                .map(|title| (*title, ""))
                .collect::<Vec<_>>();
            let case = Case {
                memo,
                applied: None,
                prefer_template: true,
                template: &template,
            };
            assert_eq!(case.titles(), titles, "{memo:?}");
        }
    }

    #[test]
    fn the_applied_titles_tell_renames_from_additions_and_deletions() {
        let changed = &[("Updates", "Recent"), ("Follow-ups List", "Tracked")][..];
        for (memo, template, sections) in [
            (
                &["Updates", "Next Steps"][..],
                ONE_ON_ONE,
                &[("Updates", "Recent"), ("Next Steps", "Follow-ups")][..],
            ),
            (
                &["Custom", "Updates", "Next Steps"],
                ONE_ON_ONE,
                &[
                    ("Updates", "Recent"),
                    ("Next Steps", "Follow-ups"),
                    ("Custom", ""),
                ],
            ),
            (
                &["One", "Two"],
                ONE_ON_ONE,
                &[("One", "Recent"), ("Two", "Follow-ups")],
            ),
            (
                &["Updates", "Next Steps"],
                changed,
                &[
                    ("Updates", "Recent"),
                    ("Follow-ups List", "Tracked"),
                    ("Next Steps", ""),
                ],
            ),
            (&["Action Items", "Updates"], GROWN, GROWN),
            (
                &["Custom", "Updates", "Action Items"],
                GROWN,
                &[GROWN, &[("Custom", "")]].concat(),
            ),
            (&["Updates"], ONE_ON_ONE, &[("Updates", "Recent")]),
            (&["Updates"], &[], &[]),
        ] {
            for prefer_template in [false, true] {
                let case = Case {
                    memo,
                    applied: APPLIED,
                    prefer_template,
                    template,
                };
                assert_eq!(case.sections(), expected(sections), "{memo:?}");
            }
        }
    }

    #[test]
    fn the_later_reorder_wins_when_the_titles_stayed_the_same() {
        let reordered = &[("Gamma", "3"), ("Alpha", "1"), ("Beta", "2")][..];
        let applied = &["Alpha", "Beta", "Gamma"][..];
        let memo = &["Beta", "Alpha", "Gamma"][..];
        let original = &[("Alpha", "1"), ("Beta", "2"), ("Gamma", "3")][..];
        for (memo, template, prefer_template, titles) in [
            (applied, reordered, false, ["Gamma", "Alpha", "Beta"]),
            (memo, reordered, true, ["Gamma", "Alpha", "Beta"]),
            (memo, reordered, false, ["Beta", "Alpha", "Gamma"]),
            (memo, original, true, ["Beta", "Alpha", "Gamma"]),
        ] {
            let case = Case {
                memo,
                applied: Some(applied),
                prefer_template,
                template,
            };
            assert_eq!(case.titles(), titles);
        }
    }
}
