use anlg_pii::Redactor;
use sqlx::SqlitePool;

use crate::{Error, Result};

/// Hides the kinds of private data chosen in Librelog from what leaves this computer. An error
/// means the choice can't be known, so nothing may be sent.
pub async fn private_data_redactor(pool: &SqlitePool) -> Result<Redactor> {
    Ok(Redactor::new(private_data_kinds(pool).await?))
}

/// The kinds of private data chosen in Librelog's settings.
pub async fn private_data_kinds(pool: &SqlitePool) -> Result<Vec<anlg_pii::Kind>> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(anlg_pii::SETTING)
            .fetch_optional(pool)
            .await
            .map_err(|source| Error::Database {
                action: "read which private data to hide",
                source,
            })?;
    let value = row
        .map(|row| serde_json::from_str::<String>(&row))
        .transpose()
        .map_err(|error| {
            Error::Invalid(format!(
                "the setting for hiding private data can't be read: {error}"
            ))
        })?;
    anlg_pii::kinds_from_setting(value.as_deref()).map_err(Error::Invalid)
}

/// Whether what is sent to `url` stays on this computer.
pub fn stays_on_this_computer(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    })
}
