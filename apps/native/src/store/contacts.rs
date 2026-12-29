use std::{collections::HashMap, io::Cursor, path::Path, sync::Arc};

use anlg_db_core::Db;
use anlg_note_library::contacts::{
    CreateHumanRequest, CreateOrganizationRequest, MergeHumansRequest, PinnedContactEntry,
    ReorderPinnedContactsRequest, SoftDeleteContactRequest, ToggleContactPinRequest,
    UpdateContactAvatarRequest, UpdateHumanRequest, UpdateOrganizationRequest, create_human,
    create_organization, merge_humans, reorder_pinned_contacts, soft_delete_contact,
    toggle_contact_pin, update_contact_avatar, update_human, update_organization,
};
use anyhow::Context as _;
use base64::{Engine as _, prelude::BASE64_STANDARD};
use gpui::{Image, ImageFormat};
use image::{DynamicImage, ImageDecoder as _, ImageReader, codecs::jpeg::JpegEncoder, imageops};
use serde_json::Value;
use sqlx::Row as _;

pub use anlg_note_library::contacts::ContactKind;

use super::owner;

const PHOTO_SIDE: u32 = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub kind: ContactKind,
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub created_at: String,
    pub organization_id: String,
    pub name: String,
    pub job_title: String,
    pub email: String,
    pub more_emails: Vec<String>,
    pub phone: String,
    pub linkedin: String,
    pub memo: String,
    pub pin: Option<i64>,
    pub photo: Option<Arc<Image>>,
    /// What the AI wrote about them.
    pub facts: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Organization {
    pub id: String,
    pub created_at: String,
    pub name: String,
    pub pin: Option<i64>,
    pub photo: Option<Arc<Image>>,
    /// Made by a shared space, which is where it changes.
    pub read_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contacts {
    pub people: Vec<Person>,
    pub organizations: Vec<Organization>,
}

impl Person {
    pub fn emails(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.email)
            .chain(&self.more_emails)
            .map(|email| email.trim())
            .filter(|email| !email.is_empty())
    }

    /// What they are called where there is no name.
    pub fn label(&self) -> &str {
        [&self.name, &self.email]
            .into_iter()
            .map(|text| text.trim())
            .find(|text| !text.is_empty())
            .unwrap_or_default()
    }

    pub fn is_like(&self, other: &Person) -> bool {
        let shares_email = self
            .emails()
            .any(|email| other.emails().any(|other| same(email, other)));
        self.id != other.id
            && (shares_email || (!self.name.trim().is_empty() && same(&self.name, &other.name)))
    }
}

fn same(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

impl Contacts {
    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    pub fn organization(&self, id: &str) -> Option<&Organization> {
        self.organizations
            .iter()
            .find(|organization| organization.id == id)
    }

    pub fn has(&self, contact: &Contact) -> bool {
        match contact.kind {
            ContactKind::Human => self.person(&contact.id).is_some(),
            ContactKind::Organization => self.organization(&contact.id).is_some(),
        }
    }
}

pub async fn load_contacts(db: &Db) -> anyhow::Result<Contacts> {
    let mut notes: HashMap<String, Vec<String>> = HashMap::new();
    let met: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT human_id, session_id FROM session_participants
         WHERE source <> 'excluded' AND deleted_at IS NULL",
    )
    .fetch_all(db.pool())
    .await?;
    for (person, note) in met {
        notes.entry(person).or_default().push(note);
    }
    // The person who uses the app is a row too, which is not a contact.
    let people = sqlx::query(
        "SELECT * FROM humans WHERE deleted_at IS NULL AND id <> owner_user_id
         ORDER BY name, email, id",
    )
    .fetch_all(db.pool())
    .await?
    .into_iter()
    .map(|row| {
        let id: String = row.try_get("id")?;
        let metadata = metadata(&row)?;
        Ok(Person {
            created_at: row.try_get("created_at")?,
            organization_id: row.try_get("organization_id")?,
            name: row.try_get("name")?,
            job_title: row.try_get("job_title")?,
            email: row.try_get("email")?,
            more_emails: texts(&metadata["additionalEmails"]),
            phone: row.try_get("phone")?,
            linkedin: row.try_get("linkedin_username")?,
            memo: row.try_get("memo")?,
            pin: pin(&row)?,
            photo: photo(&metadata),
            facts: texts(&metadata["contactSummary"]["facts"]),
            notes: notes.remove(&id).unwrap_or_default(),
            id,
        })
    })
    .collect::<Result<_, sqlx::Error>>()?;
    let organizations =
        sqlx::query("SELECT * FROM organizations WHERE deleted_at IS NULL ORDER BY name, id")
            .fetch_all(db.pool())
            .await?
            .into_iter()
            .map(|row| {
                let metadata = metadata(&row)?;
                Ok(Organization {
                    id: row.try_get("id")?,
                    created_at: row.try_get("created_at")?,
                    name: row.try_get("name")?,
                    pin: pin(&row)?,
                    photo: photo(&metadata),
                    read_only: match &metadata["teamWorkspace"] {
                        Value::Bool(shared) => *shared,
                        value => value.as_i64().is_some_and(|value| value != 0),
                    },
                })
            })
            .collect::<Result<_, sqlx::Error>>()?;
    Ok(Contacts {
        people,
        organizations,
    })
}

fn metadata(row: &sqlx::sqlite::SqliteRow) -> Result<Value, sqlx::Error> {
    let json: String = row.try_get("metadata_json")?;
    Ok(serde_json::from_str(&json).unwrap_or_default())
}

fn pin(row: &sqlx::sqlite::SqliteRow) -> Result<Option<i64>, sqlx::Error> {
    let pinned = row.try_get::<i64, _>("pinned")? != 0;
    let order: Option<i64> = row.try_get("pin_order")?;
    Ok(pinned.then(|| order.unwrap_or(i64::MAX)))
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

fn photo(metadata: &Value) -> Option<Arc<Image>> {
    let (kind, data) = metadata["avatarDataUrl"]
        .as_str()?
        .strip_prefix("data:")?
        .split_once(";base64,")?;
    let format = ImageFormat::from_mime_type(kind)?;
    let bytes = BASE64_STANDARD.decode(data).ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

pub async fn create_contact(db: &Db, kind: ContactKind, name: &str) -> anyhow::Result<Contact> {
    let id = uuid::Uuid::new_v4().to_string();
    let owner_user_id = owner(db).await?;
    let name = name.trim().to_owned();
    match kind {
        ContactKind::Human => {
            let request = CreateHumanRequest {
                id: id.clone(),
                owner_user_id,
                name,
                email: String::new(),
            };
            create_human(db.pool(), request).await
        }
        ContactKind::Organization => {
            let request = CreateOrganizationRequest {
                id: id.clone(),
                owner_user_id,
                name,
            };
            create_organization(db.pool(), request).await
        }
    }
    .map_err(anyhow::Error::msg)?;
    Ok(Contact { kind, id })
}

/// What changes in a contact. What is `None` stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContactEdit {
    pub name: Option<String>,
    pub job_title: Option<String>,
    pub organization_id: Option<String>,
    pub email: Option<String>,
    pub more_emails: Option<Vec<String>>,
    pub phone: Option<String>,
    pub linkedin: Option<String>,
    pub memo: Option<String>,
}

pub async fn edit_contact(db: &Db, contact: &Contact, edit: ContactEdit) -> anyhow::Result<()> {
    match contact.kind {
        ContactKind::Human => {
            let request = UpdateHumanRequest {
                human_id: contact.id.clone(),
                name: edit.name,
                email: edit.email,
                phone: edit.phone,
                job_title: edit.job_title,
                linkedin_username: edit.linkedin,
                memo: edit.memo,
                organization_id: edit.organization_id,
                additional_emails: edit.more_emails,
            };
            update_human(db.pool(), request).await
        }
        ContactKind::Organization => {
            let request = UpdateOrganizationRequest {
                organization_id: contact.id.clone(),
                name: edit.name,
                memo: edit.memo,
            };
            update_organization(db.pool(), request).await
        }
    }
    .map_err(anyhow::Error::msg)
}

pub async fn delete_contact(db: &Db, contact: Contact) -> anyhow::Result<()> {
    let request = SoftDeleteContactRequest {
        kind: contact.kind,
        contact_id: contact.id,
    };
    soft_delete_contact(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

pub async fn toggle_pin(db: &Db, contact: Contact) -> anyhow::Result<()> {
    let request = ToggleContactPinRequest {
        kind: contact.kind,
        contact_id: contact.id,
    };
    toggle_contact_pin(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

pub async fn order_pins(db: &Db, contacts: Vec<Contact>) -> anyhow::Result<()> {
    let contacts = contacts
        .into_iter()
        .map(|contact| PinnedContactEntry {
            kind: contact.kind,
            id: contact.id,
        })
        .collect();
    reorder_pinned_contacts(db.pool(), ReorderPinnedContactsRequest { contacts })
        .await
        .map_err(anyhow::Error::msg)
}

/// Puts what `duplicate` has in `kept`, its notes included, and deletes it.
pub async fn merge_people(db: &Db, kept: String, duplicate: String) -> anyhow::Result<()> {
    let request = MergeHumansRequest {
        selected_human_id: kept,
        duplicate_human_id: duplicate,
    };
    merge_humans(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

/// Takes the picture from a file, or away.
pub async fn set_photo(db: &Db, contact: Contact, file: Option<&Path>) -> anyhow::Result<()> {
    let avatar_data_url = match file {
        Some(file) => {
            let file = file.to_owned();
            Some(tokio::task::spawn_blocking(move || photo_url(&file)).await??)
        }
        None => None,
    };
    let request = UpdateContactAvatarRequest {
        kind: contact.kind,
        contact_id: contact.id,
        avatar_data_url,
    };
    update_contact_avatar(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

/// The middle of a picture, small, on white.
fn photo_url(file: &Path) -> anyhow::Result<String> {
    let mut decoder = ImageReader::open(file)?
        .with_guessed_format()?
        .into_decoder()?;
    let turned = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turned);
    let side = picture.width().min(picture.height());
    anyhow::ensure!(side > 0, "the picture is empty");
    let (left, top) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
    let mut picture = picture.crop_imm(left, top, side, side).into_rgba8();
    if side > PHOTO_SIDE {
        picture = imageops::resize(
            &picture,
            PHOTO_SIDE,
            PHOTO_SIDE,
            imageops::FilterType::Lanczos3,
        );
    }
    let mut flat =
        image::RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([255; 4]));
    imageops::overlay(&mut flat, &picture, 0, 0);
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(flat)
        .into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 95))
        .context("write the picture")?;
    let data = BASE64_STANDARD.encode(bytes.into_inner());
    Ok(format!("data:image/jpeg;base64,{data}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn a_person_is_edited_pinned_pictured_and_joined_with_a_duplicate() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let picture = folder.path().join("wide.png");
        image::RgbaImage::from_pixel(600, 400, image::Rgba([200, 10, 10, 255]))
            .save(&picture)
            .unwrap();
        store.block_on(|db| async move {
            let human = ContactKind::Human;
            let rafa = create_contact(&db, human, " Rafa ").await.unwrap();
            let work = create_contact(&db, ContactKind::Organization, "Aurora")
                .await
                .unwrap();
            let edit = ContactEdit {
                email: Some("rafa@aurora.com".into()),
                organization_id: Some(work.id.clone()),
                more_emails: Some(vec!["rafa@home.com".into(), "RAFA@aurora.com".into()]),
                ..Default::default()
            };
            edit_contact(&db, &rafa, edit).await.unwrap();
            toggle_pin(&db, rafa.clone()).await.unwrap();
            set_photo(&db, rafa.clone(), Some(&picture)).await.unwrap();

            let other = create_contact(&db, human, "Rafael").await.unwrap();
            let edit = ContactEdit {
                email: Some("Rafa@Home.com".into()),
                phone: Some("555".into()),
                ..Default::default()
            };
            edit_contact(&db, &other, edit).await.unwrap();

            let contacts = load_contacts(&db).await.unwrap();
            assert_eq!(contacts.organizations[0].name, "Aurora");
            let [first, second] = &contacts.people[..] else {
                panic!("two people");
            };
            assert_eq!((first.name.as_str(), first.pin.is_some()), ("Rafa", true));
            assert_eq!(first.more_emails, ["rafa@home.com"]);
            assert!(first.is_like(second) && !first.is_like(first));
            let photo = first.photo.clone().unwrap();
            let photo = image::load_from_memory(&photo.bytes).unwrap();
            assert_eq!((photo.width(), photo.height()), (256, 256));

            merge_people(&db, rafa.id.clone(), other.id).await.unwrap();
            set_photo(&db, rafa.clone(), None).await.unwrap();
            let contacts = load_contacts(&db).await.unwrap();
            assert_eq!(contacts.people.len(), 1);
            assert_eq!(contacts.people[0].phone, "555");
            assert_eq!(contacts.people[0].photo, None);

            delete_contact(&db, rafa).await.unwrap();
            delete_contact(&db, work).await.unwrap();
            assert_eq!(load_contacts(&db).await.unwrap(), Contacts::default());
        });
    }
}
