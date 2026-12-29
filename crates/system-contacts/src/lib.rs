//! People from the macOS Contacts app, offered while adding a meeting's
//! participants. Only read when the person turned it on in Settings, and
//! macOS asks for Contacts access the first time.

#[cfg(target_os = "macos")]
mod macos;

/// One person from the system's address book.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemContact {
    pub name: String,
    /// The first email address, or empty.
    pub email: String,
    pub organization: String,
    pub job_title: String,
}

/// People whose name matches `query`, a dropdown's worth. Fails when
/// Contacts access is refused; finds nobody outside macOS.
pub fn search(query: &str) -> Result<Vec<SystemContact>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    #[cfg(target_os = "macos")]
    {
        macos::search(query)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Vec::new())
    }
}

/// A contact from its address book fields; none without a name or email to
/// show, as a company card has.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn contact(
    given: &str,
    family: &str,
    organization: &str,
    job_title: &str,
    emails: &[String],
) -> Option<SystemContact> {
    let name = [given.trim(), family.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let email = emails
        .iter()
        .map(|email| email.trim())
        .find(|email| !email.is_empty())
        .unwrap_or_default()
        .to_owned();
    if name.is_empty() && email.is_empty() {
        return None;
    }
    Some(SystemContact {
        name: if name.is_empty() { email.clone() } else { name },
        email,
        organization: organization.trim().to_owned(),
        job_title: job_title.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_named_by_given_then_family_name_with_their_first_email() {
        assert_eq!(
            contact(
                " Ada ",
                "Lovelace",
                "Analytical Engines",
                "Analyst",
                &["".into(), "ada@example.com".into()]
            ),
            Some(SystemContact {
                name: "Ada Lovelace".into(),
                email: "ada@example.com".into(),
                organization: "Analytical Engines".into(),
                job_title: "Analyst".into(),
            })
        );
    }

    #[test]
    fn a_card_with_only_an_email_is_named_by_it_and_a_company_card_is_skipped() {
        assert_eq!(
            contact("", "", "", "", &["ops@example.com".into()]).map(|contact| contact.name),
            Some("ops@example.com".into())
        );
        assert_eq!(contact("", "", "Acme", "", &[]), None);
    }

    #[test]
    fn an_empty_search_finds_nobody() {
        assert_eq!(search("  "), Ok(Vec::new()));
    }
}
