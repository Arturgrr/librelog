use std::sync::Arc;

use anlg_capture_editor::History;
use anlg_capture_engine::{VideoEdit, VideoProject, VideoZoom};

use super::layout::{
    Part, Size, add_zoom, drag_span, edited_time, empty_edit, split, zooms_on_clicks,
};

/// A click this close in time is what a new zoom closes in on.
const NEAR_CLICK: f64 = 3000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Clip(usize),
    Zoom(usize),
}

/// The edit of a recording, what is chosen of it and where the playhead is, in
/// the recording's milliseconds.
pub struct State {
    pub project: VideoProject,
    loaded: Option<(f64, Size)>,
    history: History<VideoEdit>,
    /// What a drag or a slider shows before it is let go.
    draft: Option<VideoEdit>,
    pub selection: Option<Selection>,
    pub time: f64,
}

impl State {
    pub fn new(project: VideoProject) -> Self {
        let edit = project.edit.clone();
        let edit = edit.unwrap_or_else(|| empty_edit(project.entry.duration_ms as f64));
        Self {
            project,
            loaded: None,
            history: History::new(edit),
            draft: None,
            selection: None,
            time: 0.,
        }
    }

    /// A recovered recording's entry has no length or size: the file says them.
    pub fn load(&mut self, duration: f64, size: Size) {
        self.loaded = Some((duration, size));
        let empty = self.kept().clips.iter().all(|clip| clip.end_ms <= 0.);
        if duration > 0. && empty {
            self.history = History::new(empty_edit(duration));
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    pub fn duration(&self) -> f64 {
        match (self.project.entry.duration_ms, self.loaded) {
            (0, Some((duration, _))) => duration,
            (kept, _) => kept as f64,
        }
    }

    pub fn size(&self) -> Size {
        let entry = &self.project.entry;
        if entry.width > 0 && entry.height > 0 {
            return Size::new(entry.width.into(), entry.height.into());
        }
        self.loaded.map_or(Size::new(16., 9.), |(_, size)| size)
    }

    /// What was settled, which is what is saved.
    pub fn kept(&self) -> &Arc<VideoEdit> {
        self.history.present()
    }

    pub fn edit(&self) -> &VideoEdit {
        self.draft.as_ref().unwrap_or(self.history.present())
    }

    pub fn preview(&mut self, change: impl FnOnce(&mut VideoEdit)) {
        let mut edit = self.edit().clone();
        change(&mut edit);
        self.draft = Some(edit);
    }

    pub fn settle(&mut self) {
        if let Some(edit) = self.draft.take()
            && edit != **self.history.present()
        {
            self.history.commit(edit);
        }
    }

    pub fn apply(&mut self, change: impl FnOnce(&mut VideoEdit)) {
        self.preview(change);
        self.settle();
    }

    /// `base` with a part or a zoom of it moved.
    pub fn drag(&mut self, base: &VideoEdit, which: Selection, part: Part, by: f64) {
        let duration = self.duration();
        let mut edit = base.clone();
        match which {
            Selection::Clip(at) => drag_span(&mut edit.clips, at, part, by, duration),
            Selection::Zoom(at) => drag_span(&mut edit.zooms, at, part, by, duration),
        }
        self.draft = Some(edit);
    }

    pub fn selected_zoom(&self) -> Option<&VideoZoom> {
        match self.selection {
            Some(Selection::Zoom(at)) => self.edit().zooms.get(at),
            _ => None,
        }
    }

    pub fn change_zoom(&mut self, change: impl FnOnce(&mut VideoZoom)) {
        if let Some(Selection::Zoom(at)) = self.selection {
            self.preview(|edit| {
                if let Some(zoom) = edit.zooms.get_mut(at) {
                    change(zoom);
                }
            });
        }
    }

    pub fn can_cut(&self) -> bool {
        split(&self.edit().clips, self.time).is_some()
    }

    pub fn cut(&mut self) {
        if let Some(clips) = split(&self.edit().clips, self.time) {
            self.apply(|edit| edit.clips = clips);
            self.selection = None;
        }
    }

    pub fn can_remove(&self) -> bool {
        match self.selection {
            // One part has to stay.
            Some(Selection::Clip(at)) => {
                let parts = self.edit().clips.len();
                parts > 1 && at < parts
            }
            Some(Selection::Zoom(at)) => at < self.edit().zooms.len(),
            None => false,
        }
    }

    pub fn remove(&mut self) {
        if !self.can_remove() {
            return;
        }
        match self.selection.take() {
            Some(Selection::Clip(at)) => self.apply(|edit| {
                edit.clips.remove(at);
            }),
            Some(Selection::Zoom(at)) => self.apply(|edit| {
                edit.zooms.remove(at);
            }),
            None => {}
        }
    }

    pub fn can_zoom_here(&self) -> bool {
        self.zoomed_here().is_some()
    }

    /// On the click nearest in time, or the middle.
    fn zoomed_here(&self) -> Option<(Vec<VideoZoom>, usize)> {
        let away = |t_ms: u32| (f64::from(t_ms) - self.time).abs();
        let clicks = self.project.clicks.iter();
        let near = clicks
            .filter(|click| away(click.t_ms) < NEAR_CLICK)
            .min_by(|a, b| away(a.t_ms).total_cmp(&away(b.t_ms)));
        let focus = near.map_or((0.5, 0.5), |click| (click.x, click.y));
        add_zoom(&self.edit().zooms, self.time, self.duration(), focus)
    }

    pub fn zoom_here(&mut self) {
        if let Some((zooms, at)) = self.zoomed_here() {
            self.apply(|edit| edit.zooms = zooms);
            self.selection = Some(Selection::Zoom(at));
        }
    }

    pub fn zoom_on_clicks(&mut self) {
        let zooms = zooms_on_clicks(&self.project.clicks, self.duration());
        if !zooms.is_empty() {
            self.apply(|edit| edit.zooms = zooms);
        }
        self.selection = None;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) {
        self.draft = None;
        self.selection = None;
        self.history.undo();
    }

    pub fn redo(&mut self) {
        self.draft = None;
        self.selection = None;
        self.history.redo();
    }

    /// The edited movie's own time.
    pub fn edited_time(&self) -> f64 {
        edited_time(&self.edit().clips, self.time)
    }
}
