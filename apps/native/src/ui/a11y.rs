use std::collections::HashSet;

use gpui::{
    AnyWindowHandle, App, Global, HitboxBehavior, MouseButton, MouseDownEvent, MouseUpEvent,
    PlatformInput, Role, SharedString, StatefulInteractiveElement, Styled, Toggled, Window,
    accesskit,
};

use super::focus;

#[derive(Default)]
struct BlockedWindows {
    windows: HashSet<AnyWindowHandle>,
}

impl Global for BlockedWindows {}

pub fn set_window_input_blocked(window: AnyWindowHandle, blocked: bool, cx: &mut App) {
    if !cx.has_global::<BlockedWindows>() {
        if !blocked {
            return;
        }
        cx.set_global(BlockedWindows::default());
    }
    let state = cx.global_mut::<BlockedWindows>();
    if blocked {
        state.windows.insert(window);
    } else {
        state.windows.remove(&window);
    }
}

pub fn is_window_input_blocked(window: &Window, cx: &App) -> bool {
    cx.try_global::<BlockedWindows>()
        .is_some_and(|state| state.windows.contains(&window.window_handle()))
}

pub trait Accessible: StatefulInteractiveElement + Sized {
    fn a11y_button(self, label: impl Into<SharedString>) -> Self {
        focus::stop(self).role(Role::Button).aria_label(label)
    }

    fn a11y_link(self, label: impl Into<SharedString>) -> Self {
        focus::stop(self).role(Role::Link).aria_label(label)
    }

    fn a11y_switch(self, label: impl Into<SharedString>, on: bool) -> Self {
        focus::stop(self)
            .role(Role::Switch)
            .aria_label(label)
            .aria_toggled(toggled(on))
    }

    fn a11y_checkbox(self, label: impl Into<SharedString>, checked: bool) -> Self {
        focus::stop(self)
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(toggled(checked))
    }

    fn a11y_radio(self, label: impl Into<SharedString>, checked: bool) -> Self {
        focus::stop(self)
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(toggled(checked))
    }

    fn a11y_tab(self, label: impl Into<SharedString>, selected: bool) -> Self {
        focus::stop(self)
            .role(Role::Tab)
            .aria_label(label)
            .aria_selected(selected)
    }

    fn a11y_menu_item(self, label: impl Into<SharedString>) -> Self {
        self.role(Role::MenuItem).aria_label(label)
    }

    fn a11y_menu_check(self, label: impl Into<SharedString>, checked: bool) -> Self {
        self.role(Role::MenuItemCheckBox)
            .aria_label(label)
            .aria_toggled(toggled(checked))
    }

    fn a11y_menu_radio(self, label: impl Into<SharedString>, checked: bool) -> Self {
        self.role(Role::MenuItemRadio)
            .aria_label(label)
            .aria_toggled(toggled(checked))
    }

    fn a11y_row(self, label: impl Into<SharedString>, selected: bool) -> Self {
        focus::stop(self)
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(selected)
    }

    fn a11y_option(self, label: impl Into<SharedString>, selected: bool) -> Self {
        self.role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(selected)
    }

    fn a11y_group(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.role(role).aria_label(label)
    }

    fn a11y_dialog(self, label: impl Into<SharedString>) -> Self {
        self.role(Role::Dialog)
            .aria_label(label)
            .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
    }

    fn a11y_heading(self, label: impl Into<SharedString>, level: usize) -> Self {
        self.role(Role::Heading).aria_label(label).aria_level(level)
    }

    fn a11y_text(self, text: impl Into<SharedString>) -> Self {
        self.role(Role::Label).aria_value(text)
    }

    fn a11y_status(self, text: impl Into<SharedString>, assertive: bool) -> Self {
        let live = if assertive {
            accesskit::Live::Assertive
        } else {
            accesskit::Live::Polite
        };
        self.role(if assertive { Role::Alert } else { Role::Status })
            .aria_label(text)
            .a11y_synthetic_children(move |builder| builder.parent_node().set_live(live))
    }

    fn a11y_press<T: 'static>(
        self,
        cx: &gpui::Context<T>,
        press: impl Fn(&mut T, &mut gpui::Window, &mut gpui::Context<T>) + 'static,
    ) -> Self {
        let entity = cx.weak_entity();
        self.on_a11y_action(accesskit::Action::Click, move |_, window, cx| {
            if is_window_input_blocked(window, cx) {
                return;
            }
            let _ = entity.update(cx, |this, cx| press(this, window, cx));
        })
    }

    fn a11y_press_when_uncovered(self) -> Self
    where
        Self: gpui::ParentElement,
    {
        let hitbox = std::rc::Rc::new(std::cell::OnceCell::<gpui::Hitbox>::new());
        let placed = hitbox.clone();
        self.child(
            gpui::canvas(
                move |bounds, window, _| {
                    let _ = placed.set(window.insert_hitbox(bounds, HitboxBehavior::Normal));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_a11y_action(accesskit::Action::Click, move |_, window, cx| {
            let Some(hitbox) = hitbox.get() else {
                return;
            };
            let position = hitbox.bounds.center();
            if is_window_input_blocked(window, cx) || !hitbox.is_hovered_at(position, window) {
                return;
            }
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    ..MouseDownEvent::default()
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    ..MouseUpEvent::default()
                }),
                cx,
            );
        })
    }

    fn a11y_pointer_press(self) -> Self {
        self.on_click(|_, _, _| {})
    }

    fn a11y_hidden(self) -> Self {
        self.role(Role::Group)
            .a11y_synthetic_children(|builder| builder.parent_node().set_hidden())
    }

    fn a11y_disabled(self, disabled: bool) -> Self {
        if disabled {
            self.a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        } else {
            self
        }
    }
}

impl<E: StatefulInteractiveElement> Accessible for E {}

pub fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

pub(crate) trait A11yTreeSink {
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId;
    fn push_child(&mut self, id: accesskit::NodeId, node: accesskit::Node) -> bool;
    fn parent_node(&mut self) -> &mut accesskit::Node;
}

impl A11yTreeSink for gpui::A11ySubtreeBuilder<'_> {
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId {
        gpui::A11ySubtreeBuilder::synthetic_node_id(self, key)
    }

    fn push_child(&mut self, id: accesskit::NodeId, node: accesskit::Node) -> bool {
        gpui::A11ySubtreeBuilder::push_child(self, id, node)
    }

    fn parent_node(&mut self) -> &mut accesskit::Node {
        gpui::A11ySubtreeBuilder::parent_node(self)
    }
}

#[cfg(test)]
pub(crate) struct TestA11ySink {
    pub parent_id: accesskit::NodeId,
    pub parent: accesskit::Node,
    pub nodes: std::collections::HashMap<accesskit::NodeId, accesskit::Node>,
    pub order: Vec<accesskit::NodeId>,
}

#[cfg(test)]
impl TestA11ySink {
    pub fn new(role: Role) -> Self {
        Self {
            parent_id: accesskit::NodeId(1),
            parent: accesskit::Node::new(role),
            nodes: std::collections::HashMap::new(),
            order: Vec::new(),
        }
    }

    pub fn assert_valid_tree(&self) {
        let mut parents: std::collections::HashMap<accesskit::NodeId, accesskit::NodeId> =
            std::collections::HashMap::new();
        for &child in self.parent.children() {
            assert!(
                self.nodes.contains_key(&child),
                "missing child {child:?} under parent"
            );
            assert!(
                parents.insert(child, self.parent_id).is_none(),
                "duplicate parent for {child:?}"
            );
        }
        for (&id, node) in &self.nodes {
            for &child in node.children() {
                assert!(
                    self.nodes.contains_key(&child),
                    "missing child {child:?} under {id:?}"
                );
                assert!(
                    parents.insert(child, id).is_none(),
                    "node {child:?} referenced by multiple parents"
                );
            }
        }
    }
}

#[cfg(test)]
impl A11yTreeSink for TestA11ySink {
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::default();
        self.parent_id.0.hash(&mut hasher);
        key.hash(&mut hasher);
        accesskit::NodeId(hasher.finish())
    }

    fn push_child(&mut self, id: accesskit::NodeId, node: accesskit::Node) -> bool {
        if self.nodes.contains_key(&id) {
            return false;
        }
        self.parent.push_child(id);
        self.nodes.insert(id, node);
        self.order.push(id);
        true
    }

    fn parent_node(&mut self) -> &mut accesskit::Node {
        &mut self.parent
    }
}

pub fn text_runs(
    builder: &mut gpui::A11ySubtreeBuilder,
    text: &str,
    selection: Option<(usize, usize)>,
) {
    use unicode_segmentation::UnicodeSegmentation;

    let mut runs: Vec<(accesskit::NodeId, accesskit::Node, usize, Vec<usize>)> = Vec::new();
    let mut line_start = 0;
    let trailing = (text.is_empty() || text.ends_with('\n')).then_some("");
    for line in text.split_inclusive('\n').chain(trailing) {
        let graphemes = line.grapheme_indices(true).collect::<Vec<_>>();
        let chunks = if graphemes.is_empty() {
            vec![&graphemes[..]]
        } else {
            graphemes.chunks(u8::MAX as usize).collect()
        };
        let first = runs.len();
        for chunk in chunks {
            let start = chunk.first().map_or(0, |(offset, _)| *offset);
            let end = chunk.last().map_or(0, |(offset, g)| offset + g.len());
            let mut run = accesskit::Node::new(Role::TextRun);
            run.set_value(&line[start..end]);
            run.set_character_lengths(
                chunk
                    .iter()
                    .map(|(_, g)| g.len().min(u8::MAX as usize) as u8)
                    .collect::<Vec<_>>(),
            );
            let mut previous_space = true;
            let mut word_starts = Vec::new();
            for (index, (_, grapheme)) in chunk.iter().enumerate() {
                let space = grapheme.chars().all(char::is_whitespace);
                if previous_space && !space {
                    word_starts.push(index as u8);
                }
                previous_space = space;
            }
            run.set_word_starts(word_starts);
            let id = builder.synthetic_node_id(("text-run", runs.len()));
            if runs.len() > first {
                let previous = runs.last_mut().expect("run");
                previous.1.set_next_on_line(id);
                run.set_previous_on_line(previous.0);
            }
            let lengths = chunk.iter().map(|(_, g)| g.len()).collect();
            runs.push((id, run, line_start + start, lengths));
        }
        line_start += line.len();
    }
    let position = |offset: usize| {
        let (id, _, start, lengths) = runs
            .iter()
            .rev()
            .find(|(_, _, start, _)| *start <= offset)
            .or(runs.first())?;
        let mut byte = *start;
        let character_index = lengths
            .iter()
            .take_while(|length| {
                let before = byte < offset;
                byte += **length;
                before
            })
            .count();
        Some(accesskit::TextPosition {
            node: *id,
            character_index,
        })
    };
    let selection = selection.and_then(|(anchor, focus)| {
        Some(accesskit::TextSelection {
            anchor: position(anchor)?,
            focus: position(focus)?,
        })
    });
    if let Some(selection) = selection {
        builder.parent_node().set_text_selection(selection);
    }
    for (id, run, _, _) in runs {
        builder.push_child(id, run);
    }
}
