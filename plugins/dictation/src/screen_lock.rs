//! Whether the screen is locked, so the wake word doesn't listen to an empty room.

/// False when the system doesn't say.
#[cfg(target_os = "macos")]
pub(crate) async fn locked() -> bool {
    use objc2_core_foundation::{CFNumber, CFString, CFType};

    let Some(session) = objc2_core_graphics::CGSessionCopyCurrentDictionary() else {
        return false;
    };
    // Safety: the session dictionary's keys are strings and its values Core Foundation objects.
    let session = unsafe { session.cast_unchecked::<CFString, CFType>() };
    let Some(value) = session.get(&CFString::from_static_str("CGSSessionScreenIsLocked")) else {
        return false;
    };
    if let Some(locked) = value.downcast_ref::<objc2_core_foundation::CFBoolean>() {
        return locked.as_bool();
    }
    value
        .downcast_ref::<CFNumber>()
        .and_then(CFNumber::as_i32)
        .is_some_and(|locked| locked != 0)
}

/// The desktop taking input is another one while the lock screen, or a User Account Control
/// prompt, is up, and this process may not open it.
#[cfg(target_os = "windows")]
pub(crate) async fn locked() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop,
    };

    // Safety: the handle is closed at once and used for nothing else.
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(desktop) => {
                let _ = CloseDesktop(desktop);
                false
            }
            Err(_) => true,
        }
    }
}

/// GNOME, KDE and others tell logind when they lock.
#[cfg(target_os = "linux")]
pub(crate) async fn locked() -> bool {
    async fn read() -> zbus::Result<bool> {
        let connection = zbus::Connection::system().await?;
        zbus::Proxy::new(
            &connection,
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
        )
        .await?
        .get_property("LockedHint")
        .await
    }
    tokio::time::timeout(std::time::Duration::from_secs(1), read())
        .await
        .is_ok_and(|locked| locked.unwrap_or(false))
}
