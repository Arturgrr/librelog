//! One copy of the app for each folder of data. Opening it again brings the
//! window of the one that runs, with the links it was opened with.

use std::{
    fs::{File, TryLockError},
    io,
    path::Path,
};

use anyhow::Context as _;
use futures::channel::mpsc;

/// The current app takes it while it starts, to not open what this one has
/// open.
pub const LOCK: &str = "launch.lock";
#[cfg(unix)]
const SOCKET: &str = "open.sock";

/// The links of another start, none when it was only opened again.
pub type Opened = Vec<String>;

pub enum Start {
    First(Instance),
    /// Another one runs, and was told.
    Again,
}

/// Dropped, another copy may start.
pub struct Instance {
    _lock: File,
    #[cfg(unix)]
    socket: std::path::PathBuf,
    pub opened: mpsc::UnboundedReceiver<Opened>,
    pub tell: mpsc::UnboundedSender<Opened>,
}

#[cfg(unix)]
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// `None` when someone else holds it.
pub fn lock(path: &Path) -> io::Result<Option<File>> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

pub fn start(profile: &Path, links: &[String]) -> anyhow::Result<Start> {
    let file = profile.join(LOCK);
    let Some(lock) = lock(&file).with_context(|| format!("lock {}", file.display()))? else {
        tell(profile, links).context("Librelog is already open, and did not answer")?;
        return Ok(Start::Again);
    };
    let (tell, opened) = mpsc::unbounded();
    if !links.is_empty() {
        let _ = tell.unbounded_send(links.to_vec());
    }
    #[cfg(unix)]
    {
        let socket = profile.join(SOCKET);
        if let Err(error) = listen(&socket, tell.clone()) {
            tracing::warn!(%error, "opening the app again won't show it");
        }
        Ok(Start::First(Instance {
            _lock: lock,
            socket,
            opened,
            tell,
        }))
    }
    #[cfg(not(unix))]
    Ok(Start::First(Instance {
        _lock: lock,
        opened,
        tell,
    }))
}

#[cfg(unix)]
fn listen(socket: &Path, tell: mpsc::UnboundedSender<Opened>) -> io::Result<()> {
    use std::{
        io::{Read as _, Write as _},
        os::unix::{fs::PermissionsExt as _, net::UnixListener},
        time::Duration,
    };

    // Who has the lock is the only one that listens, so what is there is of
    // one that ended without closing.
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new()
        .name("librelog-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut text = String::new();
                let read = (&mut stream).take(64 * 1024).read_to_string(&mut text);
                let Ok(links) = read
                    .map_err(io::Error::other)
                    .and_then(|_| Ok(serde_json::from_str::<Opened>(&text)?))
                else {
                    continue;
                };
                if tell.unbounded_send(links).is_err() {
                    return;
                }
                let _ = stream.write_all(b"ok");
            }
        })?;
    Ok(())
}

#[cfg(unix)]
fn tell(profile: &Path, links: &[String]) -> anyhow::Result<()> {
    use std::{
        io::{Read as _, Write as _},
        net::Shutdown,
        os::unix::net::UnixStream,
        time::Duration,
    };

    // The other one may still be between the lock and the socket.
    let mut tries = 0;
    let mut stream = loop {
        match UnixStream::connect(profile.join(SOCKET)) {
            Ok(stream) => break stream,
            Err(_) if tries < 20 => tries += 1,
            Err(error) => return Err(error.into()),
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(serde_json::to_string(links)?.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    anyhow::ensure!(answer == "ok", "it did not take the links");
    Ok(())
}

#[cfg(not(unix))]
fn tell(_: &Path, _: &[String]) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn next(instance: &mut Instance) -> Opened {
        futures::executor::block_on(futures::StreamExt::next(&mut instance.opened)).unwrap()
    }

    #[test]
    fn a_second_start_hands_its_links_to_the_first_until_it_ends() {
        let profile = tempfile::tempdir().unwrap();
        // Left by one that was killed.
        std::fs::write(profile.path().join(SOCKET), "").unwrap();
        let Start::First(mut first) = start(profile.path(), &["a".into()]).unwrap() else {
            panic!("nothing else runs");
        };
        assert_eq!(next(&mut first), ["a"]);

        let again = start(profile.path(), &["b".into(), "c".into()]).unwrap();
        assert!(matches!(again, Start::Again));
        assert_eq!(next(&mut first), ["b", "c"]);
        assert!(matches!(start(profile.path(), &[]).unwrap(), Start::Again));
        assert!(next(&mut first).is_empty());

        drop(first);
        assert!(matches!(
            start(profile.path(), &[]).unwrap(),
            Start::First(_)
        ));
    }
}
