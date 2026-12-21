// Calls into Contacts are unsafe or not depending on the binding.
#![allow(unused_unsafe)]

use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_contacts::{
    CNAuthorizationStatus, CNContact, CNContactEmailAddressesKey, CNContactFamilyNameKey,
    CNContactGivenNameKey, CNContactJobTitleKey, CNContactOrganizationNameKey, CNContactStore,
    CNEntityType, CNKeyDescriptor,
};
use objc2_foundation::{NSArray, NSError, NSString};

use super::SystemContact;

/// The most people one search returns, enough for a dropdown.
const MAX_RESULTS: usize = 8;

/// How long the Contacts access prompt may wait for an answer.
const PROMPT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

pub(super) fn search(query: &str) -> Result<Vec<SystemContact>, String> {
    let store = unsafe { CNContactStore::new() };
    if !authorized(&store) {
        return Err("contacts access denied".into());
    }

    let keys: [&ProtocolObject<dyn CNKeyDescriptor>; 5] = unsafe {
        [
            ProtocolObject::from_ref(CNContactGivenNameKey),
            ProtocolObject::from_ref(CNContactFamilyNameKey),
            ProtocolObject::from_ref(CNContactOrganizationNameKey),
            ProtocolObject::from_ref(CNContactJobTitleKey),
            ProtocolObject::from_ref(CNContactEmailAddressesKey),
        ]
    };
    let keys = NSArray::from_slice(&keys);
    let predicate =
        unsafe { CNContact::predicateForContactsMatchingName(&NSString::from_str(query)) };
    let found =
        unsafe { store.unifiedContactsMatchingPredicate_keysToFetch_error(&predicate, &keys) }
            .map_err(|error| error.localizedDescription().to_string())?;

    Ok(found
        .iter()
        .filter_map(|person| read(&person))
        .take(MAX_RESULTS)
        .collect())
}

/// Whether Contacts may be read, asking the first time.
fn authorized(store: &CNContactStore) -> bool {
    let status =
        unsafe { CNContactStore::authorizationStatusForEntityType(CNEntityType::Contacts) };
    if status == CNAuthorizationStatus::Authorized {
        return true;
    }
    if status != CNAuthorizationStatus::NotDetermined {
        return false;
    }
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let completion = block2::RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        let _ = tx.send(granted.as_bool());
    });
    unsafe {
        store.requestAccessForEntityType_completionHandler(CNEntityType::Contacts, &completion)
    };
    rx.recv_timeout(PROMPT_TIMEOUT).unwrap_or(false)
}

fn read(person: &Retained<CNContact>) -> Option<SystemContact> {
    let emails = unsafe { person.emailAddresses() }
        .iter()
        .map(|labeled| unsafe { labeled.value() }.to_string())
        .collect::<Vec<_>>();
    unsafe {
        super::contact(
            &person.givenName().to_string(),
            &person.familyName().to_string(),
            &person.organizationName().to_string(),
            &person.jobTitle().to_string(),
            &emails,
        )
    }
}
