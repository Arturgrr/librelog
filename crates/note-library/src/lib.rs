//! What notes, folders and contacts go through as a whole, in the database and
//! on disk. `apps/native` shares it with `plugins/session` and `plugins/contacts`.

pub mod attachments;
pub mod captures;
pub mod contacts;
pub mod deletion;
pub mod folder_catalog;
pub mod folder_materials;
pub mod move_contents;
