use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::LazyLock,
    time::Duration,
};

use anlg_agent_access::{MeetingListItem, SearchMeetingsInput};
use anlg_db_core::Db;
use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, Render, ScrollStrategy, SharedString, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use regex::Regex;

use super::overlays::Action;
use crate::{
    assistant::citations::format_time,
    i18n::tr,
    library::Library,
    meaning::{SemanticIndex, SemanticSearchInput, meaning},
    store::{self, Contents, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, icon, icon_button, title_or_untitled},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const MAX_FOLDERS: usize = 5;
/// Actions shown beside the notes before anything is typed.
const SUGGESTED_ACTIONS: usize = 5;
const MAX_ACTIONS: usize = 8;
const MAX_SETTINGS: usize = 8;

/// Less than this is in too many notes.
const SHORTEST_INSIDE: usize = 3;
const MOST_INSIDE: usize = 8;
const PAUSE: Duration = Duration::from_millis(300);
const ROW: gpui::Pixels = px(28.);

type OpenMoment = Rc<dyn Fn(String, i64, &mut Window, &mut App)>;
type OpenNamed = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// A screen, or something to do, that the search offers beside the notes.
#[derive(Clone)]
pub struct Offer {
    pub label: SharedString,
    /// Other words it is found by.
    pub words: SharedString,
    /// Where it is, at the end of its row.
    pub hint: Option<SharedString>,
    pub icon: &'static str,
    pub run: Action,
}

/// What the search has besides what is in the library.
pub struct Offers {
    /// Everything the app can do comes first, and of the notes only the recent
    /// ones.
    pub commands: bool,
    pub actions: Vec<Offer>,
    /// The screens, and then the pages of the settings.
    pub screens: Vec<Offer>,
    pub pages: usize,
    pub settings: Vec<Offer>,
    /// The notes opened last, the last one first.
    pub recent: Vec<String>,
    pub open_note: OpenNamed,
    /// At a time of its meeting.
    pub open_moment: OpenMoment,
    pub open_folder: OpenNamed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Heading {
    Actions,
    Screens,
    Settings,
    Recent,
    Folders,
    Notes,
    Text,
    Meaning,
}

impl Heading {
    fn label(self) -> SharedString {
        match self {
            Self::Actions => tr("Actions"),
            Self::Screens => tr("Go to"),
            Self::Settings => tr("Settings"),
            Self::Recent => tr("Recent"),
            Self::Folders => tr("Folders"),
            Self::Notes => tr("All Notes"),
            Self::Text => tr("In the text"),
            Self::Meaning => tr("By meaning"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Heading(Heading),
    Action(usize),
    Screen(usize),
    Setting(usize),
    Folder(String),
    Note(usize),
    /// Something that a note says, and under it the words.
    Passage(usize),
    Excerpt(usize),
}

impl Row {
    fn opens(&self) -> bool {
        !matches!(self, Self::Heading(_) | Self::Excerpt(_))
    }
}

/// A note found by what is in it.
#[derive(Clone, Debug, PartialEq)]
struct Passage {
    by_meaning: bool,
    note: String,
    title: String,
    excerpt: String,
    /// When it was said.
    ms: Option<i64>,
}

/// Finds notes, folders and screens by name, and notes by what is in them, from
/// anywhere.
pub struct Palette {
    query: Entity<TextInput>,
    library: Entity<Library>,
    offers: Offers,
    /// Who was in each note, in lowercase.
    people: HashMap<String, String>,
    passages: Vec<Passage>,
    look: Task<()>,
    rows: Rc<Vec<Row>>,
    active: usize,
    scroll: UniformListScrollHandle,
    _people: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Palette {
    pub fn new(library: Entity<Library>, offers: Offers, cx: &mut Context<Self>) -> Self {
        let title = if offers.commands {
            tr("Search actions, notes and pages...")
        } else {
            tr("Search notes and pages...")
        };
        let query = cx.new(|cx| {
            TextInput::new(title.clone(), cx)
                .inline()
                .text_size(px(14.))
                .label(title)
        });
        let subscriptions = [
            cx.observe(&library, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.active = 0;
                    this.arrange(cx);
                    this.look_inside(cx);
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }),
        ];
        let people = cx
            .global::<Store>()
            .spawn(|db| async move { store::load_people_of_notes(&db).await });
        let people = cx.spawn(async move |this, cx| match people.await {
            Ok(Ok(people)) => {
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.people = people;
                    this.arrange(cx);
                });
            }
            failed => tracing::error!(?failed, "could not load who was in the notes"),
        });
        let mut palette = Self {
            query,
            library,
            offers,
            people: HashMap::new(),
            passages: Vec::new(),
            look: Task::ready(()),
            rows: Rc::default(),
            active: 0,
            scroll: UniformListScrollHandle::new(),
            _people: people,
            _subscriptions: subscriptions,
        };
        palette.arrange(cx);
        palette
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).buffer.text.clone();
        let contents = self.library.read(cx).contents();
        self.rows = Rc::new(rows(
            &contents,
            &self.offers,
            &self.people,
            &self.passages,
            &query,
        ));
        cx.notify();
    }

    /// Finds the notes that say what was typed, once the typing stops.
    fn look_inside(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).buffer.text.trim().to_owned();
        if query.chars().count() < SHORTEST_INSIDE {
            self.look = Task::ready(());
            if !self.passages.is_empty() {
                self.passages.clear();
                self.arrange(cx);
            }
            return;
        }
        let index = meaning(cx)
            .map(|it| it.read(cx))
            .filter(|it| it.is_ready(cx))
            .map(|it| it.index().clone());
        self.look = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let Ok(found) = this.update(cx, |this, cx| {
                let contents = this.library.read(cx).contents();
                let locked = contents.notes.iter().filter(|note| note.locked);
                let locked = locked.map(|note| note.id.clone()).collect();
                cx.global::<Store>()
                    .spawn(|db| async move { look_inside(&db, index, query, locked).await })
            }) else {
                return;
            };
            let Ok(found) = found.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.passages = found;
                this.arrange(cx);
            });
        });
    }

    /// The row that Enter opens, which is never a heading.
    fn chosen(&self) -> Option<usize> {
        let open = |index: &usize| self.rows[*index].opens();
        (self.active..self.rows.len())
            .find(open)
            .or_else(|| (0..self.rows.len()).find(open))
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        let (Some(mut at), len) = (self.chosen(), self.rows.len()) else {
            return;
        };
        loop {
            at = if back { at + len - 1 } else { at + 1 } % len;
            if self.rows[at].opens() {
                break;
            }
        }
        self.active = at;
        // The heading above comes along.
        let shown = if back { at.saturating_sub(1) } else { at };
        self.scroll.scroll_to_item(shown, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "down" => self.step(false, cx),
            "up" => self.step(true, cx),
            "enter" => {
                if let Some(index) = self.chosen() {
                    self.open(index, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let run: Action = match self.rows.get(index).cloned() {
            Some(Row::Action(index)) => self.offers.actions[index].run.clone(),
            Some(Row::Screen(index)) => self.offers.screens[index].run.clone(),
            Some(Row::Setting(index)) => self.offers.settings[index].run.clone(),
            Some(Row::Folder(path)) => {
                let open = self.offers.open_folder.clone();
                Rc::new(move |window, cx| open(path.clone(), window, cx))
            }
            Some(Row::Note(index)) => {
                let contents = self.library.read(cx).contents();
                let Some(note) = contents.notes.get(index) else {
                    return;
                };
                let (open, id) = (self.offers.open_note.clone(), note.id.clone());
                Rc::new(move |window, cx| open(id.clone(), window, cx))
            }
            Some(Row::Passage(index) | Row::Excerpt(index)) => {
                let Some(passage) = self.passages.get(index) else {
                    return;
                };
                let id = passage.note.clone();
                match passage.ms {
                    Some(ms) => {
                        let open = self.offers.open_moment.clone();
                        Rc::new(move |window, cx| open(id.clone(), ms, window, cx))
                    }
                    None => {
                        let open = self.offers.open_note.clone();
                        Rc::new(move |window, cx| open(id.clone(), window, cx))
                    }
                }
            }
            Some(Row::Heading(_)) | None => return,
        };
        cx.emit(DismissEvent);
        // After the focus is back where it was, so that a note can take it.
        window.defer(cx, move |window, cx| run(window, cx));
    }

    fn render_row(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let (label, icon_name, hint) = match &self.rows[index] {
            Row::Heading(heading) => {
                return div()
                    .h(ROW)
                    .w_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .when(index > 0, |view| {
                        view.border_t_1().border_color(colors.border_muted)
                    })
                    .text_size(px(12.))
                    .font_weight(MEDIUM)
                    .text_color(colors.text_faint)
                    .child(heading.label())
                    .into_any_element();
            }
            Row::Action(index) => {
                let offer = &self.offers.actions[*index];
                (offer.label.clone(), offer.icon, offer.hint.clone())
            }
            Row::Screen(index) => {
                let offer = &self.offers.screens[*index];
                (offer.label.clone(), offer.icon, offer.hint.clone())
            }
            Row::Setting(index) => {
                let offer = &self.offers.settings[*index];
                (offer.label.clone(), offer.icon, offer.hint.clone())
            }
            Row::Folder(path) => (path.replace('/', " / ").into(), "Folder01Icon", None),
            Row::Note(index) => {
                let contents = self.library.read(cx).contents();
                let title = contents.notes.get(*index).map(|note| note.title.as_str());
                let title = title_or_untitled(title.unwrap_or_default());
                (title, "FileTextIcon", None)
            }
            Row::Passage(index) => {
                let passage = &self.passages[*index];
                let icon_name = if passage.by_meaning {
                    "SparkleIcon"
                } else {
                    "FileTextIcon"
                };
                let hint = passage.ms.map(|ms| format_time(ms).into());
                (title_or_untitled(&passage.title), icon_name, hint)
            }
            Row::Excerpt(at) => return self.render_excerpt(index, *at, window, cx),
        };
        let active = self.chosen() == Some(index);
        div()
            .id(("result", index))
            .a11y_option(label.clone(), active)
            .h(ROW)
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::SM)
            .cursor_pointer()
            .when(active, |view| view.bg(colors.overlay_hover))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.active != index {
                    this.active = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.open(index, window, cx)))
            .child(icon(icon_name, px(14.), colors.icon_muted))
            .child(div().min_w_0().flex_1().truncate().child(label))
            .children(hint.map(|hint| {
                div()
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .font_weight(MEDIUM)
                    .text_color(colors.text_faint)
                    .child(hint)
            }))
            .into_any_element()
    }

    /// The words under the note that has them, which are one with it.
    fn render_excerpt(
        &self,
        index: usize,
        passage: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let active = self.chosen() == Some(index - 1);
        div()
            .id(("excerpt", index))
            .debug_selector(move || format!("passage-{passage}"))
            .h(ROW)
            .w_full()
            .pl(px(34.))
            .pr_3()
            .rounded(radius::SM)
            .cursor_pointer()
            .when(active, |view| view.bg(colors.overlay_hover))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.active != index - 1 {
                    this.active = index - 1;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.open(index, window, cx)))
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .child(
                div()
                    .truncate()
                    .child(SharedString::from(self.passages[passage].excerpt.clone())),
            )
            .into_any_element()
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let count = self.rows.len();
        let list = uniform_list(
            "results",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, window, cx| {
                // The rows can be fewer than when this was laid out.
                range
                    .filter(|index| *index < this.rows.len())
                    .map(|index| this.render_row(index, window, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.scroll);
        floating(window)
            .debug_selector(|| "palette".into())
            .w(px(480.))
            .capture_key_down(cx.listener(Self::key))
            .text_size(TEXT)
            .child(
                div()
                    .px_4()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(colors.border_muted)
                    .child(icon("Search01Icon", px(16.), colors.icon_muted))
                    .child(div().min_w_0().flex_1().child(self.query.clone()))
                    .child(
                        icon_button("palette-close", tr("Close"), "XIcon", window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(if count == 0 {
                div()
                    .py_6()
                    .text_center()
                    .text_color(colors.text_muted)
                    .child(tr("No results found."))
                    .into_any_element()
            } else {
                div()
                    .p(px(2.))
                    .h((ROW * count as f32).min(px(320.)) + px(4.))
                    .child(list.size_full())
                    .into_any_element()
            })
    }
}

/// The notes that have the words, and then the ones about them. A locked note
/// isn't found by what is in it.
async fn look_inside(
    db: &Db,
    index: Option<SemanticIndex>,
    query: String,
    locked: HashSet<String>,
) -> Vec<Passage> {
    let limit = Some((MOST_INSIDE + locked.len()) as u32);
    let open = |it: &MeetingListItem| !locked.contains(&it.id);
    let mut found = Vec::new();
    let words = SearchMeetingsInput {
        query: Some(query.clone()),
        limit,
        ..SearchMeetingsInput::default()
    };
    match anlg_agent_access::search_meetings(db.pool(), words).await {
        Ok(page) => {
            let page = page.meetings.into_iter().filter(|it| open(&it.meeting));
            let page = page.filter_map(|it| {
                Some(Passage {
                    by_meaning: false,
                    note: it.meeting.id,
                    title: it.meeting.title,
                    excerpt: one_line(&it.excerpt?),
                    ms: None,
                })
            });
            found.extend(page.take(MOST_INSIDE));
        }
        Err(error) => tracing::warn!(%error, "could not search inside the notes"),
    }
    if let Some(index) = index {
        let about = SemanticSearchInput {
            query,
            limit,
            ..SemanticSearchInput::default()
        };
        match index.search(about).await {
            Ok(page) => {
                let page = page.meetings.into_iter().filter(|it| open(&it.meeting));
                let page = page.take(MOST_INSIDE).map(|it| {
                    let passage = it.passages.first();
                    Passage {
                        by_meaning: true,
                        note: it.meeting.id,
                        title: it.meeting.title,
                        excerpt: passage.map_or_else(String::new, |it| one_line(&it.excerpt)),
                        ms: passage
                            .filter(|it| it.source == "transcript")
                            .and_then(|it| it.start_ms),
                    }
                });
                found.extend(page);
            }
            Err(error) => tracing::warn!(%error, "could not search by meaning"),
        }
    }
    found
}

/// The words of a piece of Markdown, without its marks.
fn one_line(text: &str) -> String {
    static PICTURE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap());
    static MARK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|\s)(?:#{1,6}|>|[-*+](?: \[[ xX]\])?)(?:\s|$)|\*\*|~~|`").unwrap()
    });
    let text = PICTURE.replace_all(text, " ");
    let text = LINK.replace_all(&text, "$1");
    let text = MARK.replace_all(&text, |mark: &regex::Captures| {
        if mark[0].trim().len() < mark[0].len() {
            " "
        } else {
            ""
        }
    });
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lowercase and without accents, to compare what is typed with a name.
pub fn plain(text: &str) -> String {
    use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};
    text.nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .collect::<String>()
        .to_lowercase()
}

/// The offers that have every word of the search, those that have it whole in
/// their name first.
fn found_offers(offers: &[Offer], query: &str) -> Vec<usize> {
    let words: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<_> = offers
        .iter()
        .enumerate()
        .filter_map(|(index, offer)| {
            let label = plain(&offer.label);
            let all = format!("{label} {}", plain(&offer.words));
            words
                .iter()
                .all(|word| all.contains(word))
                .then(|| (!label.contains(query), index))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, index)| index).collect()
}

fn rows(
    contents: &Contents,
    offers: &Offers,
    people: &HashMap<String, String>,
    passages: &[Passage],
    typed: &str,
) -> Vec<Row> {
    let query = plain(typed.trim());
    let matches = |index: &usize| {
        let note = &contents.notes[*index];
        query.is_empty()
            || plain(&note.title).contains(&query)
            || people
                .get(&note.id)
                .is_some_and(|people| plain(people).contains(&query))
    };
    let recent: Vec<usize> = offers
        .recent
        .iter()
        .filter_map(|id| contents.notes.iter().position(|note| &note.id == id))
        .collect();
    let of_all = if offers.commands {
        0..0
    } else {
        0..contents.notes.len()
    };
    let notes = of_all
        .filter(|index| !recent.contains(index))
        .filter(&matches)
        .map(Row::Note)
        .collect();
    let recent = recent
        .iter()
        .copied()
        .filter(&matches)
        .map(Row::Note)
        .collect();
    let most = match (offers.commands, query.is_empty()) {
        (true, _) => usize::MAX,
        (false, true) => SUGGESTED_ACTIONS,
        (false, false) => MAX_ACTIONS,
    };
    let actions = found_offers(&offers.actions, &query);
    let actions = actions.into_iter().take(most).map(Row::Action).collect();
    // The pages of the settings come only when they are looked for.
    let shown = if query.is_empty() && !offers.commands {
        offers.screens.len() - offers.pages
    } else {
        offers.screens.len()
    };
    let screens = found_offers(&offers.screens[..shown], &query);
    let screens = screens.into_iter().map(Row::Screen).collect();
    let settings = if query.is_empty() {
        Vec::new()
    } else {
        found_offers(&offers.settings, &query)
    };
    let settings = settings
        .into_iter()
        .take(MAX_SETTINGS)
        .map(Row::Setting)
        .collect();
    let folder = query.trim_start_matches('#');
    let folders = contents
        .folders
        .iter()
        .filter(|path| !offers.commands && !folder.is_empty() && plain(path).contains(folder))
        .take(MAX_FOLDERS)
        .cloned()
        .map(Row::Folder)
        .collect();
    let named: Vec<&str> = (0..contents.notes.len())
        .filter(&matches)
        .map(|index| &*contents.notes[index].id)
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    let mut inside = [Vec::new(), Vec::new()];
    for (index, passage) in passages.iter().enumerate() {
        let id = &*passage.note;
        let open = contents.notes.iter().any(|it| it.id == id && !it.locked);
        let shown = !offers.commands && !query.is_empty();
        if !shown || !open || named.contains(&id) || seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let rows = &mut inside[usize::from(passage.by_meaning)];
        rows.push(Row::Passage(index));
        if !passage.excerpt.is_empty() {
            rows.push(Row::Excerpt(index));
        }
    }
    let [text, meaning] = inside;
    let mut sections: Vec<(Heading, Vec<Row>)> = vec![
        (Heading::Actions, actions),
        (Heading::Screens, screens),
        (Heading::Settings, settings),
        (Heading::Recent, recent),
        (Heading::Folders, folders),
        (Heading::Notes, notes),
        (Heading::Text, text),
        (Heading::Meaning, meaning),
    ];
    if offers.commands {
        sections[1..4].rotate_right(1);
    } else if query.is_empty() {
        sections[..4].rotate_right(1);
    }
    sections
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .flat_map(|(heading, rows)| std::iter::once(Row::Heading(heading)).chain(rows))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::NoteItem;

    #[test]
    fn notes_are_found_by_title_and_by_who_was_there() {
        let note = |id: &str, title: &str| NoteItem {
            id: id.into(),
            title: title.into(),
            created_at: chrono::Utc::now(),
            folders: Vec::new(),
            locked: false,
            sensitive: false,
        };
        let contents = Contents {
            notes: vec![
                note("a", "Lançamento"),
                note("b", "Semanal"),
                note("c", "Notas"),
            ],
            folders: vec!["Trabalho".into(), "Trabalho/Lançamentos".into()],
            ..Default::default()
        };
        let offer = |label: &'static str, words: &'static str| Offer {
            label: label.into(),
            words: words.into(),
            hint: None,
            icon: "NoteIcon",
            run: Rc::new(|_, _| {}),
        };
        let mut offers = Offers {
            commands: false,
            actions: vec![offer("Nova nota", "criar")],
            screens: vec![
                offer("Tarefas", ""),
                offer("Notas", ""),
                offer("Privacidade", "Configurações"),
            ],
            pages: 1,
            settings: vec![offer("Notas de reunião", "microfone")],
            recent: vec!["c".into(), "gone".into()],
            open_note: Rc::new(|_, _, _| {}),
            open_folder: Rc::new(|_, _, _| {}),
            open_moment: Rc::new(|_, _, _, _| {}),
        };
        let people = HashMap::from([("b".to_owned(), "rafa lima rafa@aurora.com".to_owned())]);
        let found = |offers: &Offers, typed| rows(&contents, offers, &people, &[], typed);
        let rows = |typed| found(&offers, typed);
        assert_eq!(
            rows(""),
            [
                Row::Heading(Heading::Recent),
                Row::Note(2),
                Row::Heading(Heading::Actions),
                Row::Action(0),
                Row::Heading(Heading::Screens),
                Row::Screen(0),
                Row::Screen(1),
                Row::Heading(Heading::Notes),
                Row::Note(0),
                Row::Note(1),
            ]
        );
        assert_eq!(
            rows("lanca"),
            [
                Row::Heading(Heading::Folders),
                Row::Folder("Trabalho/Lançamentos".into()),
                Row::Heading(Heading::Notes),
                Row::Note(0),
            ]
        );
        assert_eq!(rows("Rafa"), [Row::Heading(Heading::Notes), Row::Note(1)]);
        assert_eq!(rows("nota criar")[1], Row::Action(0));
        assert!(rows("nada").is_empty());
        assert_eq!(
            rows("microfone"),
            [Row::Heading(Heading::Settings), Row::Setting(0)]
        );
        assert_eq!(rows("privacidade")[1], Row::Screen(2));

        offers.commands = true;
        assert_eq!(
            found(&offers, ""),
            [
                Row::Heading(Heading::Actions),
                Row::Action(0),
                Row::Heading(Heading::Recent),
                Row::Note(2),
                Row::Heading(Heading::Screens),
                Row::Screen(0),
                Row::Screen(1),
                Row::Screen(2),
            ]
        );
        assert!(found(&offers, "lanca").is_empty());
    }

    #[test]
    fn an_excerpt_has_the_words_without_the_marks() {
        let text = "# Decisions\n\n- [x] It is **15 January**, see [the plan](https://a.b)\n\
            - A smaller - group\n\nThe screen:![](a.png)The numbers";
        assert_eq!(
            one_line(text),
            "Decisions It is 15 January, see the plan A smaller group The screen: The numbers"
        );
    }
}
