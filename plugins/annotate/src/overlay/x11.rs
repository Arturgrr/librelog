//! The overlay's input shape as the X server sees it, on a connection of
//! our own. XTest replays a scroll the
//! overlay caught, once it lets the pointer through.

use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClipOrdering, ConnectionExt as _,
};
use x11rb::protocol::xtest::ConnectionExt as _;

use super::shape::Shape;

/// A fresh connection each time: these calls are rare, and one must not
/// depend on the state of the last.
pub struct Server;

fn connect() -> Result<x11rb::rust_connection::RustConnection, String> {
    x11rb::connect(None)
        .map(|(connection, _)| connection)
        .map_err(|error| format!("could not reach the X server: {error}"))
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Shape for Server {
    fn passes_pointer(&self, xid: u32) -> Result<bool, String> {
        let connection = connect()?;
        let reply = connection
            .shape_get_rectangles(xid, SK::INPUT)
            .map_err(text)?
            .reply()
            .map_err(text)?;
        Ok(reply.rectangles.is_empty())
    }

    fn release(&self, xid: u32) -> Result<(), String> {
        let connection = connect()?;
        connection
            .shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, xid, 0, 0, &[])
            .map_err(text)?
            .check()
            .map_err(text)?;
        connection.flush().map_err(text)
    }

    fn scroll(&self, button: u8) -> Result<(), String> {
        let connection = connect()?;
        for kind in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            connection
                .xtest_fake_input(kind, button, x11rb::CURRENT_TIME, x11rb::NONE, 0, 0, 0)
                .map_err(text)?
                .check()
                .map_err(text)?;
        }
        connection.flush().map_err(text)
    }

    fn unmap(&self, xid: u32) -> Result<(), String> {
        let connection = connect()?;
        self.release(xid)?;
        connection
            .unmap_window(xid)
            .map_err(text)?
            .check()
            .map_err(text)?;
        connection.flush().map_err(text)
    }
}
