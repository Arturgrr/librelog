//! The credentials one Librelog copy saved in the Windows Credential Manager. `keyring` names each
//! `<account>.<service>`, and Windows only filters by how a name starts.

use windows::Win32::Security::Credentials::{
    CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
};
use windows::core::PCWSTR;

/// Win32's ERROR_NOT_FOUND, for a person with no credential at all.
const NOT_FOUND: windows::core::HRESULT = windows::core::HRESULT::from_win32(1168);

/// Deletes every credential of `service` and returns how many there were.
pub(crate) fn forget(service: &str) -> Result<u32, String> {
    let ending = format!(".{service}");
    let mut count = 0;
    let mut found: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: both out pointers live through the call.
    match unsafe { CredEnumerateW(PCWSTR::null(), None, &mut count, &mut found) } {
        Ok(()) => {}
        Err(error) if error.code() == NOT_FOUND => return Ok(0),
        Err(error) => return Err(error.to_string()),
    }
    let mut forgotten = 0;
    let mut failed = None;
    for index in 0..count as usize {
        // SAFETY: Windows returned `count` pointers to credentials, valid until CredFree.
        let credential = unsafe { &**found.add(index) };
        // SAFETY: the name is a string that ends in zero, in the same block.
        let name = unsafe { credential.TargetName.to_string() }.unwrap_or_default();
        if credential.Type != CRED_TYPE_GENERIC || !name.ends_with(&ending) {
            continue;
        }
        // SAFETY: as above.
        match unsafe { CredDeleteW(PCWSTR(credential.TargetName.0), CRED_TYPE_GENERIC, None) } {
            Ok(()) => forgotten += 1,
            Err(error) => failed = Some(error.to_string()),
        }
    }
    // SAFETY: allocated by CredEnumerateW, and not used after this.
    unsafe { CredFree(found.cast()) };
    failed.map_or(Ok(forgotten), Err)
}
