use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_callback::WlCallback, wl_registry::WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue};

/// A private connection to the compositor whose every wait ends.
pub struct Wire<S> {
    pub connection: Connection,
    pub globals: GlobalList,
    pub queue: EventQueue<S>,
}

/// State that hears the answer to [`Wire::roundtrip`].
pub trait Synced {
    fn synced(&mut self) -> &mut bool;
}

impl<S> Wire<S>
where
    S: Synced + Dispatch<WlRegistry, GlobalListContents> + Dispatch<WlCallback, ()> + 'static,
{
    pub fn open(connection: Connection) -> Result<Self, String> {
        let (globals, queue) =
            registry_queue_init::<S>(&connection).map_err(|error| error.to_string())?;
        Ok(Self {
            connection,
            globals,
            queue,
        })
    }

    /// Applies the compositor's events, waiting up to `timeout` for some or
    /// until `wake` is readable, which returns true.
    pub fn wait(
        &mut self,
        state: &mut S,
        timeout: Duration,
        wake: Option<BorrowedFd<'_>>,
    ) -> Result<bool, String> {
        let lost = |error: WaylandError| format!("the compositor closed the connection: {error}");
        let pending = |queue: &mut EventQueue<S>, state: &mut S| {
            queue
                .dispatch_pending(state)
                .map_err(|error| error.to_string())
        };
        if pending(&mut self.queue, state)? > 0 {
            return Ok(false);
        }
        match self.connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            result => result.map_err(lost)?,
        }
        let mut woken = false;
        if let Some(guard) = self.queue.prepare_read() {
            let timeout = Timespec {
                tv_sec: timeout.as_secs() as _,
                tv_nsec: timeout.subsec_nanos() as _,
            };
            let fd = guard.connection_fd();
            let mut fds = vec![PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            fds.extend(wake.map(|wake| PollFd::from_borrowed_fd(wake, PollFlags::IN)));
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.to_string()),
            }
            woken = fds.get(1).is_some_and(|wake| !wake.revents().is_empty());
            if !fds[0].revents().is_empty() {
                match guard.read() {
                    Err(WaylandError::Io(error))
                        if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    result => {
                        result.map_err(lost)?;
                    }
                }
            }
        }
        pending(&mut self.queue, state)?;
        Ok(woken)
    }

    /// Waits until the compositor has handled everything asked so far.
    pub fn roundtrip(&mut self, state: &mut S, timeout: Duration) -> Result<(), String> {
        *state.synced() = false;
        self.connection.display().sync(&self.queue.handle(), ());
        let deadline = Instant::now() + timeout;
        while !*state.synced() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the compositor did not answer".into());
            }
            self.wait(state, left, None)?;
        }
        Ok(())
    }
}

/// The events every state ignores, and the roundtrip's answer.
macro_rules! common_dispatch {
    ($state:ty) => {
        impl crate::wire::Synced for $state {
            fn synced(&mut self) -> &mut bool {
                &mut self.synced
            }
        }

        impl wayland_client::Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()>
            for $state
        {
            fn event(
                state: &mut Self,
                _: &wayland_client::protocol::wl_callback::WlCallback,
                _: wayland_client::protocol::wl_callback::Event,
                _: &(),
                _: &wayland_client::Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
                state.synced = true;
            }
        }

        impl
            wayland_client::Dispatch<
                wayland_client::protocol::wl_registry::WlRegistry,
                wayland_client::globals::GlobalListContents,
            > for $state
        {
            fn event(
                _: &mut Self,
                _: &wayland_client::protocol::wl_registry::WlRegistry,
                _: wayland_client::protocol::wl_registry::Event,
                _: &wayland_client::globals::GlobalListContents,
                _: &wayland_client::Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
            }
        }
    };
}
pub(crate) use common_dispatch;
