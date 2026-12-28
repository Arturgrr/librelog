mod note;
mod notes;
mod shell;
mod tasks;
#[cfg(test)]
mod tests;

pub use shell::{Quit, Shell, bind_keys};
