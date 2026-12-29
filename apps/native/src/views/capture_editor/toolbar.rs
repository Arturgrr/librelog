use anlg_capture_editor::{Action, COLORS, SIZES, Size, TOOLS, Tool};
use gpui::{Context, Div, Role, SharedString, Stateful, Window, div, prelude::*, px};

use super::{
    CaptureEditor,
    controls::{IconButton, Press, ghost, pressable},
    panel::to_hsla,
};
use crate::{
    i18n::tr,
    ui::{
        a11y::{Accessible, toggled},
        components::icon,
        theme::theme,
        tooltip::{shortcut, tooltip},
    },
};

pub(super) const HEIGHT: f32 = 44.;
/// From this width of the window on, the names of the actions fit beside them in
/// every language.
const WIDE: f32 = 1220.;

fn look(tool: Tool) -> (&'static str, SharedString, &'static str) {
    match tool {
        Tool::Select => ("tool-select", tr("Select"), "Cursor01Icon"),
        Tool::Arrow => ("tool-arrow", tr("Arrow"), "EditorArrowIcon"),
        Tool::Line => ("tool-line", tr("Line"), "EditorLineIcon"),
        Tool::Rect => ("tool-rect", tr("Rectangle"), "SquareIcon"),
        Tool::Ellipse => ("tool-ellipse", tr("Ellipse"), "EditorEllipseIcon"),
        Tool::Pen => ("tool-pen", tr("Pen"), "PencilIcon"),
        Tool::Highlighter => ("tool-highlighter", tr("Highlighter"), "HighlighterIcon"),
        Tool::Text => ("tool-text", tr("Text"), "TextIcon"),
        Tool::Pixelate => ("tool-pixelate", tr("Pixelate"), "EditorPixelateIcon"),
        Tool::Counter => ("tool-counter", tr("Counter"), "EditorCounterIcon"),
        Tool::Crop => ("tool-crop", tr("Crop"), "EditorCropIcon"),
    }
}

fn color_label(index: usize) -> SharedString {
    match index {
        0 => tr("Red"),
        1 => tr("Orange"),
        2 => tr("Yellow"),
        3 => tr("Green"),
        4 => tr("Blue"),
        5 => tr("White"),
        _ => tr("Black"),
    }
}

fn size_label(size: Size) -> SharedString {
    match size {
        Size::S => tr("Small"),
        Size::M => tr("Medium"),
        Size::L => tr("Large"),
    }
}

impl CaptureEditor {
    fn divider(window: &Window) -> Div {
        div()
            .mx(px(6.))
            .h_5()
            .w(px(1.))
            .flex_shrink_0()
            .bg(theme(window).border)
    }

    pub(super) fn render_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let editor = &self.editor;
        let style = editor.style();
        let press = |button: IconButton, run: Press| {
            let enabled = button.enabled;
            button.build(window).when(enabled, |view| {
                view.on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            })
        };
        let tools = TOOLS.iter().map(|item| {
            let tool = item.tool;
            let (id, label, image) = look(tool);
            IconButton::new(id, label, image)
                .keys(item.key.to_ascii_uppercase().to_string().into())
                .on(editor.tool() == tool)
                .build(window)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |editor| editor.set_tool(tool));
                }))
        });
        let swatches = COLORS.iter().enumerate().map(|(index, (color, _))| {
            let (color, on) = (*color, style.color == *color);
            pressable(("color", index), color_label(index), true, window)
                .size_6()
                .rounded_full()
                .aria_toggled(toggled(on))
                .tooltip(tooltip(color_label(index), None))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |editor| editor.set_color(color));
                }))
                .child(
                    div()
                        .relative()
                        .size_4()
                        .rounded_full()
                        .bg(to_hsla(color))
                        .border_1()
                        .border_color(gpui::rgba(0x0000002e))
                        .when(on, |view| {
                            view.child(
                                div()
                                    .absolute()
                                    .inset(px(-4.))
                                    .rounded_full()
                                    .border_2()
                                    .border_color(colors.foreground),
                            )
                        }),
                )
        });
        let sizes = SIZES.iter().map(|(size, _, dot)| {
            let (size, on) = (*size, style.size == *size);
            ghost(("size", size as usize), size_label(size), true, window)
                .w_7()
                .aria_toggled(toggled(on))
                .when(on, |view| view.bg(colors.overlay_pressed))
                .tooltip(tooltip(size_label(size), None))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |editor| editor.set_size(size));
                }))
                .child(div().size(px(*dot)).rounded_full().bg(colors.foreground))
        });
        div()
            .id("capture-toolbar")
            .a11y_group(Role::Toolbar, tr("Screenshot editor"))
            .h(px(HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px_2()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.layer_1)
            .child(div().flex().items_center().gap(px(2.)).children(tools))
            .child(Self::divider(window))
            .child(
                div()
                    .id("capture-colors")
                    .a11y_group(Role::Group, tr("Color"))
                    .flex()
                    .items_center()
                    .children(swatches),
            )
            .child(Self::divider(window))
            .child(
                div()
                    .id("capture-sizes")
                    .a11y_group(Role::Group, tr("Size"))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .children(sizes),
            )
            .child(Self::divider(window))
            .child(press(
                IconButton::new("undo", tr("Undo"), "EditorUndoIcon")
                    .keys(shortcut("Z", false))
                    .enabled(editor.can_undo()),
                |this, window, cx| this.change(window, cx, |editor| editor.undo()),
            ))
            .child(press(
                IconButton::new("redo", tr("Redo"), "EditorRedoIcon")
                    .keys(shortcut("Z", true))
                    .enabled(editor.can_redo()),
                |this, window, cx| this.change(window, cx, |editor| editor.redo()),
            ))
            .child(Self::divider(window))
            .child(press(
                IconButton::new("background", tr("Background"), "PaletteIcon")
                    .on(self.panel_open)
                    .enabled(!editor.is_cropping()),
                |this, _, cx| {
                    this.panel_open = !this.panel_open;
                    cx.notify();
                },
            ))
            .child(div().min_w_2().flex_1())
            .child(self.render_actions(window, cx))
    }

    fn render_actions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let enabled = !self.editor.is_running();
        let wide = window.viewport_size().width >= px(WIDE);
        let run = |view: Stateful<Div>, action: Action| {
            view.when(enabled, |view| {
                view.on_click(cx.listener(move |this, _, window, cx| this.run(action, window, cx)))
            })
        };
        let quiet = |id: &'static str,
                     tip: SharedString,
                     name: SharedString,
                     keys: SharedString,
                     image: &'static str,
                     action: Action| {
            let view = ghost(id, tip.clone(), enabled, window)
                .px(px(6.))
                .gap(px(6.))
                .tooltip(tooltip(tip, Some(keys)))
                .child(icon(image, px(16.), colors.foreground))
                .when(wide, |view| view.child(name));
            run(view, action)
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(quiet(
                "copy",
                tr("Copy"),
                tr("Copy"),
                shortcut("C", false),
                "CopyIcon",
                Action::Copy,
            ))
            .child(quiet(
                "open",
                tr("Merge and open in your image app"),
                tr("Merge and open"),
                shortcut("E", false),
                "ExternalLinkIcon",
                Action::Open,
            ))
            .child(quiet(
                "save-as",
                tr("Save As…"),
                tr("Save As…"),
                shortcut("S", true),
                "Download01Icon",
                Action::SaveAs,
            ))
            .child(run(
                pressable("save", tr("Save"), enabled, window)
                    .h_7()
                    .px(px(9.))
                    .gap(px(6.))
                    .bg(colors.bg_contrast)
                    .text_color(colors.primary_foreground)
                    .when(enabled, |view| view.hover(|view| view.opacity(0.85)))
                    .tooltip(tooltip(tr("Save"), Some(shortcut("S", false))))
                    .child(icon("FloppyDiskIcon", px(16.), colors.primary_foreground))
                    .child(tr("Save")),
                Action::Save,
            ))
    }
}
