mod automations;
mod calendar;
pub mod capture_editor;
mod capture_page;
mod captures;
pub mod changelog;
mod chat;
mod contact_page;
mod contacts;
mod dialog;
mod dictation_audio;
mod dictation_page;
mod dictations;
mod diff;
mod examples;
mod folder_page;
mod folders;
mod format_page;
mod icon_picker;
mod insights;
mod list_column;
mod lock_screen;
mod meeting;
mod meeting_captures;
mod menu;
mod model_names;
mod new_task;
mod note;
mod note_filing;
mod note_types;
mod notes;
pub mod onboarding;
pub(crate) mod overlays;
mod page;
mod palette;
mod permission_blocks;
mod picker;
mod place_picker;
mod record;
pub(crate) mod saver;
pub mod settings;
mod shell;
mod summary;
mod task_list;
mod tasks;
mod template_page;
mod templates;
#[cfg(test)]
mod tests;
mod trash;

pub use shell::{
    Left, NewNote, OpenSettings, Quit, Search, Shell, ToggleChat, ToggleSidebar, bind_keys,
    set_up_again,
};
