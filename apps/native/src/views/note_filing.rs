//! What a note is filed as: its type, and the folders the model suggests.

use gpui::{Context, Entity, Render, SharedString, Subscription, Window, div, prelude::*, px};

use super::{
    overlays::{Anchor, Overlays},
    picker::{Choice, Mark, Picker},
};
use crate::{
    i18n::{fill, tr},
    library::{Library, Live},
    store::{self, NoteTypes, Store, is_under, same_name},
    summarizer::summarizer,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon},
        theme::{MEDIUM, Theme, radius, theme},
    },
};

pub const NEW: &str = "new:";

/// The type and the subtype of a note.
pub struct NoteTypeView {
    note: String,
    types: Entity<Live<NoteTypes>>,
    overlays: Entity<Overlays>,
    anchors: [Anchor; 2],
    _changes: Subscription,
}

impl NoteTypeView {
    pub fn new(note: String, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let of = note.clone();
        let types = Live::new(
            &["note_types", "sessions"],
            move |db| {
                let note = of.clone();
                Box::pin(async move { store::load_note_types(&db, Some(&note)).await })
            },
            cx,
        );
        Self {
            note,
            _changes: cx.observe(&types, |_, _, cx| cx.notify()),
            types,
            overlays,
            anchors: Default::default(),
        }
    }

    /// Asks for the type, or for the subtype of the one it has.
    fn choose(&mut self, subtype: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (types, view) = (self.types.clone(), cx.weak_entity());
        let placeholder = if subtype {
            tr("Search or create subtype")
        } else {
            tr("Search or create type")
        };
        let picker = cx.new(|cx| {
            Picker::new(
                placeholder,
                tr("Nothing here yet."),
                move |query, cx| {
                    let types = types.read(cx).value();
                    let (kind, sub) = &types.chosen;
                    if subtype {
                        choices(&types, kind, sub, query)
                    } else {
                        choices(&types, "", kind, query)
                    }
                },
                move |key, _, cx| {
                    let _ = view.update(cx, |view, cx| view.chosen(subtype, key, cx));
                },
                cx,
            )
        });
        let position = self.anchors[usize::from(subtype)].below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn chosen(&mut self, subtype: bool, key: &str, cx: &mut Context<Self>) {
        let (kind, _) = self.types.read(cx).value().chosen.clone();
        if !subtype && key == kind {
            return;
        }
        let (note, key) = (self.note.clone(), key.to_owned());
        let work = cx.global::<Store>().spawn(move |db| async move {
            let parent = if subtype { kind.as_str() } else { "" };
            let id = match key.strip_prefix(NEW) {
                Some(name) => store::create_note_type(&db, parent, name).await?,
                None => key,
            };
            // Another type has other subtypes.
            let (kind, sub) = if subtype {
                (kind, id)
            } else {
                (id, String::new())
            };
            store::set_note_type(&db, &note, &kind, &sub).await
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not update the note type."), cx);
        });
    }

    fn render_part(
        &self,
        subtype: bool,
        name: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let label = match (name, subtype) {
            (Some(name), _) => name.to_owned().into(),
            (None, true) => tr("No subtype"),
            (None, false) => tr("No type"),
        };
        let what = if subtype { tr("Subtype") } else { tr("Type") };
        let id = if subtype { "note-subtype" } else { "note-type" };
        let muted = name.is_none();
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w_16()
                    .flex_shrink_0()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(what.clone()),
            )
            .child(
                div()
                    .id(id)
                    .debug_selector(|| id.into())
                    .a11y_button(format!("{what}: {label}"))
                    .relative()
                    .min_w_0()
                    .flex_1()
                    .h_7()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(radius::MD)
                    .text_size(TEXT)
                    .when(muted, |view| view.text_color(colors.text_muted))
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose(subtype, window, cx)),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(label))
                    .child(icon("ArrowDown01Icon", px(14.), colors.icon_muted))
                    .child(self.anchors[usize::from(subtype)].track()),
            )
    }
}

/// The types with a name like that, the one that can be made of it, and none.
pub fn choices(types: &NoteTypes, parent: &str, chosen: &str, query: &str) -> Vec<Choice> {
    let wanted = query.to_lowercase();
    let mut choices: Vec<_> = types
        .under(parent)
        .filter(|it| it.name.to_lowercase().contains(&wanted))
        .map(|it| Choice {
            key: it.id.clone(),
            label: it.name.clone().into(),
            mark: if it.id == chosen {
                Mark::Chosen
            } else {
                Mark::None
            },
            ..Choice::default()
        })
        .collect();
    if !query.is_empty() && !types.under(parent).any(|it| same_name(&it.name, query)) {
        choices.push(Choice {
            key: format!("{NEW}{query}"),
            label: fill(tr("Create \"{name}\""), "name", query),
            icon: Some("PlusIcon"),
            ..Choice::default()
        });
    }
    if query.is_empty() && !chosen.is_empty() {
        choices.push(Choice {
            label: tr("Clear"),
            icon: Some("Cancel01Icon"),
            ..Choice::default()
        });
    }
    choices
}

impl Render for NoteTypeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let types = self.types.read(cx).value();
        let name = |id: &str| types.find(id).map(|it| it.name.as_str());
        let (kind, sub) = &types.chosen;
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.render_part(false, name(kind), window, cx))
            .when(!kind.is_empty(), |view| {
                view.child(self.render_part(true, name(sub), window, cx))
            })
    }
}

/// The folders that the model suggests after a summary.
pub struct SuggestedFolders {
    note: String,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    _changes: [Subscription; 2],
}

impl SuggestedFolders {
    pub fn new(
        note: String,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            note,
            _changes: [
                cx.observe(&library, |_, _, cx| cx.notify()),
                cx.observe(&summarizer(cx), |_, _, cx| cx.notify()),
            ],
            library,
            overlays,
        }
    }

    /// The ones that the note is not in.
    fn listed(&self, cx: &gpui::App) -> Vec<String> {
        let contents = self.library.read(cx).contents();
        let note = contents.notes.iter().find(|note| note.id == self.note);
        let is_in = |path: &str| {
            note.is_some_and(|note| note.folders.iter().any(|folder| is_under(folder, path)))
        };
        let suggested = summarizer(cx).read(cx).suggested_folders(&self.note);
        suggested.iter().filter(|it| !is_in(it)).cloned().collect()
    }

    fn accept(&mut self, folders: Vec<String>, cx: &mut Context<Self>) {
        let note = self.note.clone();
        let work = cx.global::<Store>().spawn(move |db| async move {
            for folder in folders {
                store::add_note_folder(&db, &note, &folder).await?;
            }
            Ok(())
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not change the folder."), cx);
        });
    }

    fn dismiss(&mut self, folder: &str, cx: &mut Context<Self>) {
        let mut left = self.listed(cx);
        left.retain(|other| other != folder);
        summarizer(cx).update(cx, |summarizer, cx| {
            summarizer.suggest_folders(&self.note, left, cx);
        });
    }

    fn render_folder(
        &self,
        index: usize,
        path: String,
        colors: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shown = path.replace('/', " / ");
        let (accepted, dismissed) = (path.clone(), path.clone());
        div()
            .h_6()
            .max_w_full()
            .flex()
            .items_center()
            .rounded(radius::SM)
            .border_1()
            .border_dashed()
            .border_color(colors.border_base)
            .text_color(colors.text_muted)
            .child(
                div()
                    .id(("suggested", index))
                    .debug_selector(move || format!("suggested-{path}"))
                    .a11y_button(fill(tr("Put in {path}"), "path", &accepted))
                    .h_full()
                    .min_w_0()
                    .pl(px(6.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .hover(|view| view.text_color(colors.text_base))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.accept(vec![accepted.clone()], cx);
                    }))
                    .child(icon("PlusIcon", px(11.), colors.icon_muted))
                    .child(div().min_w_0().truncate().child(shown)),
            )
            .child(
                div()
                    .id(("dismiss", index))
                    .debug_selector({
                        let path = dismissed.clone();
                        move || format!("dismiss-{path}")
                    })
                    .a11y_button(fill(tr("Dismiss {path}"), "path", &dismissed))
                    .h_full()
                    .w_5()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss(&dismissed, cx)))
                    .child(icon("Cancel01Icon", px(11.), colors.icon_muted)),
            )
    }
}

impl Render for SuggestedFolders {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let folders = self.listed(cx);
        if folders.is_empty() {
            return div().into_any_element();
        }
        let all = folders.clone();
        let label: SharedString = tr("Suggested");
        div()
            .id("suggested-folders")
            .a11y_group(gpui::Role::Group, tr("Suggested folders"))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_size(TEXT_XS)
            .child(
                div()
                    .pr(px(2.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(colors.text_faint)
                    .child(icon("SparkleIcon", px(12.), colors.icon_muted))
                    .child(label),
            )
            .children(
                folders
                    .into_iter()
                    .enumerate()
                    .map(|(index, path)| self.render_folder(index, path, colors, cx)),
            )
            .child(
                div()
                    .id("suggested-all")
                    .debug_selector(|| "suggested-all".into())
                    .a11y_button(tr("Accept all"))
                    .h_6()
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(radius::SM)
                    .font_weight(MEDIUM)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .child(tr("Accept all"))
                    .on_click(cx.listener(move |this, _, _, cx| this.accept(all.clone(), cx))),
            )
            .into_any_element()
    }
}
