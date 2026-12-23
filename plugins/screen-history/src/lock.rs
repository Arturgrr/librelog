//! Whether the session is locked; `None` when the system doesn't tell.

#[cfg(target_os = "macos")]
pub async fn locked() -> Option<bool> {
    use objc2_core_foundation::{CFBoolean, CFNumber, CFString};
    use objc2_core_graphics::CGSessionCopyCurrentDictionary;

    // No dictionary: no login session on this screen.
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return Some(true);
    };
    // The keys of `CGSession.h` hold CFBooleans or CFNumbers; the lock's is
    // there only while the screen is locked.
    let session = unsafe { session.cast_unchecked::<CFString, objc2_core_foundation::CFType>() };
    let on = |key: &'static str| {
        let value = session.get(&CFString::from_static_str(key))?;
        if let Some(boolean) = value.downcast_ref::<CFBoolean>() {
            return Some(boolean.as_bool());
        }
        value
            .downcast_ref::<CFNumber>()
            .and_then(CFNumber::as_i32)
            .map(|number| number != 0)
    };
    Some(
        on("CGSSessionScreenIsLocked") == Some(true)
            || on("kCGSSessionOnConsoleKey") == Some(false),
    )
}

#[cfg(target_os = "windows")]
pub async fn locked() -> Option<bool> {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
        OpenInputDesktop, UOI_NAME,
    };

    // While the lock screen, a sign-in or an elevation prompt is up, the
    // input goes to the Winlogon desktop, which an app may not open.
    let desktop = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) };
    let Ok(desktop) = desktop else {
        return Some(true);
    };
    let mut name = [0_u16; 64];
    let read = unsafe {
        GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
    };
    let _ = unsafe { CloseDesktop(desktop) };
    read.ok()?;
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    Some(!String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("default"))
}

/// logind's `LockedHint`, which GNOME, KDE Plasma and the usual lockers set.
/// The session is the process's own, or the person's display session when the
/// process has none, as under a systemd user unit.
#[cfg(target_os = "linux")]
pub async fn locked() -> Option<bool> {
    let read = async {
        let bus = zbus::Connection::system().await?;
        let session = zbus::Proxy::new(
            &bus,
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
        )
        .await?;
        session.get_property::<bool>("LockedHint").await
    };
    match tokio::time::timeout(std::time::Duration::from_secs(2), read).await {
        Ok(Ok(locked)) => Some(locked),
        Ok(Err(error)) => {
            tracing::debug!(%error, "screen lock");
            None
        }
        Err(_) => None,
    }
}
