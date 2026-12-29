//! The keys that the apps keep in the keychain of the system.

mod chunked;

use chunked::ChunkedError;

const SECURE_STORE_SUFFIX: &str = "secure-store";
#[cfg(target_os = "macos")]
const MACOS_KEYCHAIN_ACCESS_ERROR_PREFIX: &str = "macOS couldn't access your login Keychain.";
#[cfg(target_os = "linux")]
const LINUX_SECRET_SERVICE_ACCESS_ERROR: &str =
    "Linux couldn't access Secret Service. Unlock your login keyring, then try again.";
#[cfg(target_os = "linux")]
const LINUX_SECRET_SERVICE_UNAVAILABLE_ERROR: &str =
    "Linux Secret Service is unavailable. Start your desktop keyring service, then try again.";

#[cfg(target_os = "macos")]
const ERR_SEC_AUTH_FAILED: i32 = -25293;

/// The name that the keys of the app `identifier` are kept under.
pub fn service(identifier: &str) -> String {
    // A portable copy keeps its keys apart from an installed one's on the same computer, so
    // forgetting them leaves the others.
    if anlg_portable::is_portable() {
        return format!("{identifier}.portable.{SECURE_STORE_SUFFIX}");
    }
    format!("{identifier}.{SECURE_STORE_SUFFIX}")
}

fn secure_store_error(error: keyring::Error) -> String {
    #[cfg(target_os = "macos")]
    if keychain_error_code(&error) == Some(ERR_SEC_AUTH_FAILED) {
        return format!(
            "{MACOS_KEYCHAIN_ACCESS_ERROR_PREFIX} Use “Repair Keychain Access” below, then try again."
        );
    }

    #[cfg(target_os = "linux")]
    match error {
        keyring::Error::NoStorageAccess(_) => {
            return LINUX_SECRET_SERVICE_ACCESS_ERROR.to_string();
        }
        keyring::Error::PlatformFailure(_) => {
            return LINUX_SECRET_SERVICE_UNAVAILABLE_ERROR.to_string();
        }
        _ => {}
    }

    error.to_string()
}

#[cfg(target_os = "macos")]
fn keychain_error_code(error: &keyring::Error) -> Option<i32> {
    let source = match error {
        keyring::Error::PlatformFailure(source) | keyring::Error::NoStorageAccess(source) => source,
        _ => return None,
    };

    source
        .downcast_ref::<security_framework::base::Error>()
        .map(|error| error.code())
}

/// One secret of an app in the keychain of the system.
pub struct Secret {
    service: String,
    account: String,
}

impl Secret {
    /// The one that the app `identifier` keeps as `key` in `scope`.
    pub fn new(identifier: &str, scope: &str, key: &str) -> Result<Self, String> {
        if scope.trim().is_empty() || key.trim().is_empty() {
            return Err("secure-store scope and key must not be empty".to_string());
        }
        Ok(Self {
            service: service(identifier),
            account: format!("{scope}:{key}"),
        })
    }

    fn slot(&self) -> impl Fn(&str) -> Result<keyring::Entry, String> + '_ {
        |account| keyring::Entry::new(&self.service, account).map_err(secure_store_error)
    }

    pub fn read(&self) -> Result<Option<String>, String> {
        match chunked::read(self.slot(), &self.account) {
            Ok(secret) => Ok(Some(secret)),
            Err(ChunkedError::Keyring(keyring::Error::NoEntry)) => Ok(None),
            Err(error) => Err(chunked_error(error)),
        }
    }

    pub fn write(&self, value: &str) -> Result<(), String> {
        chunked::write(self.slot(), &self.account, value).map_err(chunked_error)
    }

    pub fn delete(&self) -> Result<(), String> {
        chunked::delete(self.slot(), &self.account).map_err(chunked_error)
    }
}

fn chunked_error(error: ChunkedError) -> String {
    match error {
        ChunkedError::Keyring(error) => secure_store_error(error),
        ChunkedError::Slot(error) => error,
        ChunkedError::Incomplete => {
            "secure-store secret is incomplete; save it again to repair it".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_bundle_identifiers_to_secure_store_services() {
        for (identifier, expected) in [
            (
                "com.arturgrr.librelog",
                "com.arturgrr.librelog.secure-store",
            ),
            (
                "com.arturgrr.librelog.dev",
                "com.arturgrr.librelog.dev.secure-store",
            ),
            (
                "com.arturgrr.librelog.nightly",
                "com.arturgrr.librelog.nightly.secure-store",
            ),
        ] {
            assert_eq!(
                service(identifier),
                expected,
                "unexpected service for {identifier}"
            );
        }
    }
}
