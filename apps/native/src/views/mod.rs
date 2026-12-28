mod calendar;
mod contact_page;
mod contacts;
mod dialog;
mod folder_page;
mod folders;
mod format_page;
mod icon_picker;
mod list_column;
mod menu;
mod new_task;
mod note;
mod notes;
mod overlays;
mod page;
mod palette;
mod picker;
mod place_picker;
mod saver;
mod shell;
mod task_list;
mod tasks;
mod template_page;
mod templates;
#[cfg(test)]
mod tests;
mod trash;

pub use shell::{NewNote, Quit, Search, Shell, ToggleSidebar, bind_keys};
