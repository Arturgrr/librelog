use anlg_local_stt_engine::SttModelInfo;
use gpui::{Div, Role, SharedString, Window, div, prelude::*, px};

use super::{Best, Entry, Row, TranscriptionPage};
use crate::{
    i18n::{fill, number, tr},
    models::{benchmarks, pick::Known},
    ui::{
        components::TEXT_XS,
        theme::{MEDIUM, radius, theme},
    },
    views::settings::ai::kit,
};

const COLUMNS: usize = 3;

struct Column<'a> {
    row: &'a Row,
    info: &'a SttModelInfo,
}

/// The one in use, then the best ones that know every language.
fn columns<'a>(entry: &'a Entry, languages: &[String], chosen: Option<&str>) -> Vec<Column<'a>> {
    let column = |row: &'a Row| {
        let info = &row.local.as_ref()?.info;
        Some(Column { row, info })
    };
    let (used, others): (Vec<_>, Vec<_>) = entry
        .rows
        .iter()
        .filter_map(column)
        .partition(|it| Some(&*it.row.id) == chosen);
    let others = others
        .into_iter()
        .filter(|it| Known::of(it.info).covers(languages));
    used.into_iter().chain(others).take(COLUMNS).collect()
}

fn is_best(row: &Row) -> bool {
    matches!(row.best, Some(Best::Languages | Best::Cpu))
}

impl TranscriptionPage {
    /// Up to three models of this computer, side by side.
    pub(super) fn render_compare(
        &self,
        entry: &Entry,
        chosen: Option<&str>,
        window: &Window,
    ) -> Option<Div> {
        let colors = theme(window);
        let language = self.languages.first()?;
        let columns = columns(entry, &self.languages, chosen);
        if columns.len() < 2 {
            return None;
        }
        let records: Vec<_> = columns
            .iter()
            .map(|it| benchmarks::benchmark(&it.row.id, language))
            .collect();
        let best = benchmarks::best(&records);
        let cells = |of: &dyn Fn(usize, &Column) -> gpui::AnyElement| -> Vec<_> {
            let columns = columns.iter().enumerate();
            columns.map(|(at, column)| of(at, column)).collect()
        };
        let text = |text: SharedString| div().child(text).into_any_element();
        let spoken = kit::language_list(std::slice::from_ref(language));
        let rows = [
            (
                fill(tr("Errors in {language}"), "language", &spoken),
                cells(&|at, _| {
                    let Some(record) = records[at] else {
                        return div()
                            .text_color(colors.text_faint)
                            .child(tr("Not measured"))
                            .into_any_element();
                    };
                    let of = if record.words {
                        tr("of words")
                    } else {
                        tr("of characters")
                    };
                    let cell = div()
                        .when(best == Some(at), |view| {
                            view.font_weight(gpui::FontWeight::SEMIBOLD)
                        })
                        .child(format!("{}% {of}", number(record.value, 2)))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(colors.text_faint)
                                .child(record.dataset),
                        );
                    kit::hinted(cell, ("errors", at), record.source.into()).into_any_element()
                }),
            ),
            (
                tr("When it transcribes"),
                cells(&|_, it| {
                    text(if it.row.live {
                        tr("Live, no wait")
                    } else {
                        tr("After you stop")
                    })
                }),
            ),
            (
                tr("Languages"),
                cells(&|_, it| {
                    text(match &it.info.languages[..] {
                        known if known.iter().any(|code| code == "*") => tr("About 100"),
                        [only] => kit::language_list(std::slice::from_ref(only)).into(),
                        known => known.len().to_string().into(),
                    })
                }),
            ),
            (
                tr("Size"),
                cells(&|_, it| {
                    let bytes = it.info.size_bytes.filter(|bytes| *bytes > 0);
                    text(bytes.map_or_else(|| "—".into(), |bytes| kit::size(bytes).into()))
                }),
            ),
        ];
        let label = || div().w(px(116.)).flex_shrink_0().py(px(6.)).pr_3();
        let last = rows.len() - 1;
        let shaded = |at: usize| is_best(columns[at].row);
        let head = div()
            .id("compared-names")
            .flex()
            .role(Role::Row)
            .child(label().id("compared-corner").role(Role::ColumnHeader))
            .children(columns.iter().enumerate().map(|(at, column)| {
                div()
                    .id(("compared", at))
                    .debug_selector(|| format!("compared-{}", column.row.id))
                    .role(Role::ColumnHeader)
                    .aria_label(column.row.name.clone())
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .mr_3()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .rounded_t(radius::MD)
                    .when(shaded(at), |view| view.bg(colors.layer_2))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(MEDIUM)
                            .child(column.row.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .when(shaded(at), |view| {
                                view.child(kit::tag(tr("Recommended"), true, window))
                            })
                            .when(Some(&*column.row.id) == chosen, |view| {
                                view.child(kit::tag(tr("In use"), false, window))
                            }),
                    )
            }));
        let rows = rows.into_iter().enumerate().map(|(index, (name, cells))| {
            div()
                .id(("compared-row", index))
                .flex()
                .role(Role::Row)
                .child(
                    label()
                        .id(("compared-name", index))
                        .role(Role::RowHeader)
                        .border_t_1()
                        .border_color(colors.border_base)
                        .text_color(colors.text_muted)
                        .child(name),
                )
                .children(cells.into_iter().enumerate().map(|(at, cell)| {
                    div()
                        .id(("compared-cell", index * COLUMNS + at))
                        .role(Role::Cell)
                        .flex_1()
                        .min_w_0()
                        .px_2()
                        .py(px(6.))
                        .mr_3()
                        .border_t_1()
                        .border_color(colors.border_base)
                        .when(shaded(at), |view| view.bg(colors.layer_2))
                        .when(index == last, |view| view.rounded_b(radius::MD))
                        .child(cell)
                }))
        });
        let table = div()
            .id("compare")
            .debug_selector(|| "compare".into())
            .role(Role::Table)
            .aria_label(tr("Model comparison"))
            .flex()
            .flex_col()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(head)
            .children(rows);
        Some(
            kit::section(tr("Compare"), None, window)
                .child(table)
                .child(kit::faint(
                    tr("Error rates are measured on public test recordings; lower is better. Only figures from the same test are compared, and the lowest is in bold."),
                    window,
                )),
        )
    }
}
