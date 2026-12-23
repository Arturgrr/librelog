//! What a script would reach if it were allowed to: whether its source
//! mentions `fetch`, the hosts written in it, and the hash an approval names.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

const MAX_HOSTS: usize = 12;

/// What the person is asked to allow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptAccess {
    /// SHA-256 of the source. Approving a script stores this.
    pub hash: String,
    /// It mentions `fetch`.
    pub network: bool,
    /// The hosts of the addresses written in its `fetch` calls.
    pub hosts: Vec<String>,
    /// Some address is put together as it runs, so `hosts` may miss it.
    pub partial: bool,
}

static FETCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bfetch\b").unwrap());
static FETCH_ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bfetch\s*\(\s*["'`]([a-zA-Z][a-zA-Z0-9+.-]*://[^/"'`\s?#$]+)"#).unwrap()
});

pub fn access(source: &str) -> ScriptAccess {
    let calls = FETCH.find_iter(source).count();
    let mut found = 0;
    let mut hosts: Vec<String> = FETCH_ADDRESS
        .captures_iter(source)
        .filter_map(|call| {
            let host = url::Url::parse(&format!("{}/", &call[1])).ok()?;
            found += 1;
            Some(host.host_str()?.to_owned())
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    let partial = found < calls || hosts.len() > MAX_HOSTS;
    hosts.truncate(MAX_HOSTS);
    ScriptAccess {
        hash: Sha256::digest(source.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        network: calls > 0,
        hosts,
        partial,
    }
}
