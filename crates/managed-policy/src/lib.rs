//! What an organization locks on the computers it manages: a configuration profile on macOS, Group
//! Policy (the registry) on Windows. A policy turns a feature off where it starts and leaves the
//! person's own settings as they were, so they are back once the policy is lifted.
//!
//! Read once per process: a change takes effect the next time Librelog opens.

use std::collections::BTreeSet;
use std::sync::OnceLock;

/// The preference domain a macOS profile sets, whichever build of Librelog reads it.
pub const MACOS_DOMAIN: &str = "com.arturgrr.librelog";
/// The key a Windows policy sets, in HKEY_LOCAL_MACHINE or HKEY_CURRENT_USER.
pub const WINDOWS_KEY: &str = r"SOFTWARE\Policies\Librelog";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Feature {
    Updates,
    Meetings,
    AiRewriting,
    Transformations,
    Labs,
    Annotate,
}

impl Feature {
    pub const ALL: [Self; 6] = [
        Self::Updates,
        Self::Meetings,
        Self::AiRewriting,
        Self::Transformations,
        Self::Labs,
        Self::Annotate,
    ];

    /// The name the app and the CLI know it by.
    pub fn id(self) -> &'static str {
        match self {
            Self::Updates => "updates",
            Self::Meetings => "meetings",
            Self::AiRewriting => "ai_rewriting",
            Self::Transformations => "transformations",
            Self::Labs => "labs",
            Self::Annotate => "annotate",
        }
    }

    /// The value an administrator sets to lock it.
    pub fn policy_name(self) -> &'static str {
        match self {
            Self::Updates => "DisableUpdates",
            Self::Meetings => "DisableMeetings",
            Self::AiRewriting => "DisableAIRewriting",
            Self::Transformations => "DisableTransformations",
            Self::Labs => "DisableLabs",
            Self::Annotate => "DisableAnnotate",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    disabled: BTreeSet<Feature>,
}

impl Policy {
    pub fn of(features: impl IntoIterator<Item = Feature>) -> Self {
        Self {
            disabled: features.into_iter().collect(),
        }
    }

    fn read(is_set: impl Fn(&str) -> bool) -> Self {
        Self::of(
            Feature::ALL
                .into_iter()
                .filter(|feature| is_set(feature.policy_name())),
        )
    }

    pub fn disables(&self, feature: Feature) -> bool {
        self.disabled.contains(&feature)
    }

    pub fn disabled(&self) -> impl Iterator<Item = Feature> + '_ {
        self.disabled.iter().copied()
    }
}

/// This computer's policy; empty when nobody manages it, and always on Linux.
pub fn current() -> &'static Policy {
    static CURRENT: OnceLock<Policy> = OnceLock::new();
    CURRENT.get_or_init(|| {
        // Lets a development build show what a managed computer sees.
        #[cfg(debug_assertions)]
        if let Ok(names) = std::env::var("LIBRELOG_MANAGED_POLICY") {
            return Policy::read(|name| names.split(',').any(|set| set.trim() == name));
        }
        Policy::read(platform::is_set)
    })
}

pub fn disables(feature: Feature) -> bool {
    current().disables(feature)
}

/// Fails with what to tell the person when their organization locked `feature`.
pub fn check(feature: Feature) -> Result<(), Managed> {
    if disables(feature) {
        return Err(Managed(feature));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Managed(pub Feature);

impl std::fmt::Display for Managed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "turned off by your organization ({})",
            self.0.policy_name()
        )
    }
}

impl std::error::Error for Managed {}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_core_foundation::{
        CFBoolean, CFNumber, CFPreferencesAppValueIsForced, CFPreferencesCopyAppValue, CFString,
    };

    /// Only a value a profile forces counts: anyone can write their own with `defaults`.
    pub fn is_set(name: &str) -> bool {
        let key = CFString::from_str(name);
        let domain = CFString::from_str(super::MACOS_DOMAIN);
        if !CFPreferencesAppValueIsForced(&key, &domain) {
            return false;
        }
        let Some(value) = CFPreferencesCopyAppValue(&key, &domain) else {
            return false;
        };
        if let Some(value) = value.downcast_ref::<CFBoolean>() {
            return value.as_bool();
        }
        value
            .downcast_ref::<CFNumber>()
            .and_then(|value| value.as_i64())
            .is_some_and(|value| value != 0)
    }
}

#[cfg(windows)]
mod platform {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    /// The computer's policy wins over the user's, as Group Policy has it.
    pub fn is_set(name: &str) -> bool {
        [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
            .into_iter()
            .find_map(|hive| {
                RegKey::predef(hive)
                    .open_subkey(super::WINDOWS_KEY)
                    .ok()?
                    .get_value::<u32, _>(name)
                    .ok()
            })
            .is_some_and(|value| value != 0)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub fn is_set(_name: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_only_what_the_policy_names() {
        let policy = Policy::read(|name| name == "DisableLabs" || name == "DisableUpdates");
        assert!(policy.disables(Feature::Labs));
        assert!(!policy.disables(Feature::Meetings));
        assert_eq!(
            policy.disabled().map(Feature::id).collect::<Vec<_>>(),
            ["updates", "labs"]
        );
        assert_eq!(Policy::read(|_| false), Policy::default());
    }

    #[test]
    fn says_who_turned_it_off() {
        assert_eq!(
            Managed(Feature::Annotate).to_string(),
            "turned off by your organization (DisableAnnotate)"
        );
    }
}
