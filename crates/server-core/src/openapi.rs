//! The OpenAPI description served at `/v1/openapi.json`.
//!
//! Request and response bodies come from the protocol crate's schemas, so the
//! document cannot drift from the types the server actually reads and writes.

use anlg_server_protocol as p;
use schemars::JsonSchema;
use serde_json::{Map, Value, json};

/// (method, path, summary, request body, response body)
type Operation = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

const OPERATIONS: &[Operation] = &[
    (
        "get",
        "/v1/info",
        "Who the server is and what it offers",
        None,
        Some("ServerInfo"),
    ),
    (
        "get",
        "/v1/status",
        "Health, disk, queue and recent errors (admins)",
        None,
        Some("ServerStatus"),
    ),
    (
        "get",
        "/v1/settings",
        "The server's settings (admins)",
        None,
        Some("ServerSettings"),
    ),
    (
        "patch",
        "/v1/settings",
        "Change the server's settings (admins)",
        Some("UpdateServerSettings"),
        Some("ServerSettings"),
    ),
    (
        "post",
        "/v1/update",
        "Pull and restart the latest server image (admins)",
        None,
        None,
    ),
    (
        "post",
        "/v1/pair",
        "Pair a device with a pairing code",
        Some("PairRequest"),
        Some("PairResponse"),
    ),
    (
        "post",
        "/v1/pairing-codes",
        "Make a code to pair another device or invite a person",
        Some("CreatePairingCode"),
        Some("PairingCode"),
    ),
    ("get", "/v1/me", "The signed-in user", None, Some("User")),
    (
        "patch",
        "/v1/me",
        "Change the signed-in user",
        Some("UpdateUser"),
        Some("User"),
    ),
    ("get", "/v1/devices", "Paired devices", None, None),
    ("delete", "/v1/devices/{id}", "Remove a device", None, None),
    (
        "get",
        "/v1/users",
        "People on the server (admins)",
        None,
        None,
    ),
    (
        "patch",
        "/v1/users/{id}",
        "Change a person's role, quota or access (admins)",
        Some("UpdateUser"),
        Some("User"),
    ),
    (
        "delete",
        "/v1/users/{id}",
        "Remove a person (admins)",
        None,
        None,
    ),
    ("get", "/v1/tokens", "Personal API tokens", None, None),
    (
        "post",
        "/v1/tokens",
        "Create a personal API token",
        Some("CreateApiToken"),
        Some("CreatedApiToken"),
    ),
    ("delete", "/v1/tokens/{id}", "Revoke a token", None, None),
    (
        "get",
        "/v1/spaces",
        "Spaces the caller belongs to",
        None,
        None,
    ),
    (
        "post",
        "/v1/spaces",
        "Create a space",
        Some("CreateSpace"),
        Some("Space"),
    ),
    (
        "get",
        "/v1/spaces/{space_id}",
        "One space",
        None,
        Some("Space"),
    ),
    (
        "patch",
        "/v1/spaces/{space_id}",
        "Change a space",
        Some("UpdateSpace"),
        Some("Space"),
    ),
    (
        "delete",
        "/v1/spaces/{space_id}",
        "Delete a space",
        None,
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/members",
        "Members of a space",
        None,
        None,
    ),
    (
        "patch",
        "/v1/spaces/{space_id}/members/{user_id}",
        "Change a member's role",
        Some("UpdateMember"),
        Some("Member"),
    ),
    (
        "delete",
        "/v1/spaces/{space_id}/members/{user_id}",
        "Remove a member or leave",
        None,
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/invitations",
        "Pending invitations",
        None,
        None,
    ),
    (
        "post",
        "/v1/spaces/{space_id}/invitations",
        "Invite someone to a space",
        Some("CreateInvitation"),
        Some("CreatedInvitation"),
    ),
    (
        "delete",
        "/v1/spaces/{space_id}/invitations/{id}",
        "Cancel an invitation",
        None,
        None,
    ),
    (
        "post",
        "/v1/invitations/preview",
        "Show what an invitation leads to before accepting it",
        Some("AcceptInvitation"),
        None,
    ),
    (
        "post",
        "/v1/invitations/accept",
        "Accept an invitation",
        Some("AcceptInvitation"),
        Some("Space"),
    ),
    (
        "get",
        "/v1/spaces/{space_id}/keys",
        "Wrapped space keys for the caller",
        None,
        None,
    ),
    (
        "put",
        "/v1/spaces/{space_id}/keys",
        "Store wrapped space keys for members",
        Some("PutKeyGrants"),
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/shares",
        "Notes and folders shared with guests",
        None,
        None,
    ),
    (
        "post",
        "/v1/spaces/{space_id}/shares",
        "Share a note or folder",
        Some("CreateResourceShare"),
        Some("ResourceShare"),
    ),
    (
        "delete",
        "/v1/spaces/{space_id}/shares/{id}",
        "Stop sharing",
        None,
        None,
    ),
    (
        "get",
        "/v1/shared",
        "What others shared with the caller",
        None,
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/comments",
        "Comments on notes",
        None,
        None,
    ),
    (
        "post",
        "/v1/spaces/{space_id}/comments",
        "Comment on a note",
        Some("CreateComment"),
        Some("Comment"),
    ),
    (
        "post",
        "/v1/spaces/{space_id}/changes",
        "Push changes",
        Some("PushChanges"),
        Some("PushResult"),
    ),
    (
        "get",
        "/v1/spaces/{space_id}/changes",
        "Pull changes after a sequence number",
        None,
        Some("PullResult"),
    ),
    (
        "get",
        "/v1/spaces/{space_id}/records/{record_id}",
        "Versions of a record",
        None,
        None,
    ),
    (
        "post",
        "/v1/spaces/{space_id}/restore",
        "Restore a version or a deleted record",
        None,
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/deleted",
        "Recently deleted records",
        None,
        None,
    ),
    (
        "post",
        "/v1/files",
        "Start an upload",
        Some("CreateFile"),
        Some("FileInfo"),
    ),
    ("get", "/v1/files", "Files the caller uploaded", None, None),
    (
        "put",
        "/v1/files/{id}/parts/{part}",
        "Upload one 8 MB part",
        None,
        None,
    ),
    (
        "post",
        "/v1/files/{id}/complete",
        "Finish an upload",
        None,
        Some("FileInfo"),
    ),
    (
        "get",
        "/v1/files/{id}",
        "Download a file (supports Range)",
        None,
        None,
    ),
    (
        "get",
        "/v1/files/{id}/info",
        "A file's metadata",
        None,
        Some("FileInfo"),
    ),
    (
        "get",
        "/v1/files/{id}/link",
        "A link that opens the file for six hours",
        None,
        Some("ViewLink"),
    ),
    ("delete", "/v1/files/{id}", "Delete a file", None, None),
    (
        "post",
        "/v1/jobs",
        "Queue processing",
        Some("CreateJob"),
        Some("Job"),
    ),
    ("get", "/v1/jobs", "The caller's jobs", None, None),
    (
        "get",
        "/v1/jobs/{id}",
        "One job, waiting for it with ?wait=seconds",
        None,
        Some("Job"),
    ),
    ("delete", "/v1/jobs/{id}", "Cancel a job", None, None),
    (
        "get",
        "/v1/models",
        "Models the processing engine offers",
        None,
        None,
    ),
    (
        "post",
        "/v1/models/{kind}/{id}",
        "Download a model (admins)",
        None,
        None,
    ),
    (
        "delete",
        "/v1/models/{kind}/{id}",
        "Delete a model (admins)",
        None,
        None,
    ),
    (
        "post",
        "/v1/search",
        "Search a space by meaning",
        Some("SearchRequest"),
        None,
    ),
    (
        "post",
        "/v1/search/words",
        "Search a space by words",
        Some("SearchRequest"),
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/notes/{note_id}",
        "A note the caller may read",
        None,
        None,
    ),
    (
        "get",
        "/v1/spaces/{space_id}/notes/{note_id}/transcript",
        "A note's transcript",
        None,
        None,
    ),
    (
        "get",
        "/v1/events",
        "Live events (WebSocket)",
        None,
        Some("Event"),
    ),
    (
        "get",
        "/v1/live/{space_id}/{doc_id}",
        "Collaborative editing relay (WebSocket)",
        None,
        None,
    ),
    (
        "get",
        "/v1/publications",
        "The caller's public links",
        None,
        None,
    ),
    (
        "post",
        "/v1/publications",
        "Publish a file as a link",
        Some("CreatePublication"),
        Some("CreatedPublication"),
    ),
    (
        "patch",
        "/v1/publications/{id}",
        "Change a link's controls",
        Some("UpdatePublication"),
        Some("Publication"),
    ),
    ("delete", "/v1/publications/{id}", "Unpublish", None, None),
    (
        "get",
        "/v1/publications/{id}/comments",
        "Comments viewers left",
        None,
        None,
    ),
    ("get", "/v1/reports", "Abuse reports (admins)", None, None),
    (
        "post",
        "/v1/reports/{id}/resolve",
        "Resolve a report (admins)",
        Some("ResolveReport"),
        Some("Report"),
    ),
    ("get", "/v1/webhooks", "Webhooks", None, None),
    (
        "post",
        "/v1/webhooks",
        "Create a webhook",
        Some("CreateWebhook"),
        Some("CreatedWebhook"),
    ),
    (
        "patch",
        "/v1/webhooks/{id}",
        "Change a webhook",
        Some("UpdateWebhook"),
        Some("Webhook"),
    ),
    (
        "delete",
        "/v1/webhooks/{id}",
        "Delete a webhook",
        None,
        None,
    ),
    (
        "get",
        "/v1/webhooks/{id}/deliveries",
        "Recent deliveries",
        None,
        None,
    ),
    (
        "post",
        "/v1/webhooks/{id}/test",
        "Send a test delivery",
        None,
        None,
    ),
    (
        "get",
        "/v1/destinations",
        "Automatic exports (Obsidian, Notion, calendar)",
        None,
        None,
    ),
    (
        "post",
        "/v1/destinations",
        "Add an export",
        Some("CreateDestination"),
        Some("Destination"),
    ),
    (
        "delete",
        "/v1/destinations/{id}",
        "Remove an export",
        None,
        None,
    ),
    (
        "post",
        "/v1/destinations/{id}/run",
        "Run an export now",
        None,
        None,
    ),
    (
        "get",
        "/v1/mcp/approvals",
        "Agents waiting for the caller's approval",
        None,
        None,
    ),
    (
        "post",
        "/v1/mcp/approvals/claim",
        "Claim an agent's code",
        None,
        Some("McpApproval"),
    ),
    (
        "post",
        "/v1/mcp/approvals/{id}",
        "Approve or deny an agent",
        Some("ApproveMcp"),
        None,
    ),
    (
        "get",
        "/v1/mcp/clients",
        "Agents connected to the caller's account",
        None,
        None,
    ),
    (
        "delete",
        "/v1/mcp/clients/{id}",
        "Disconnect an agent",
        None,
        None,
    ),
    (
        "get",
        "/openai/v1/models",
        "OpenAI-compatible model list",
        None,
        None,
    ),
    (
        "post",
        "/openai/v1/audio/transcriptions",
        "OpenAI-compatible transcription",
        None,
        None,
    ),
    (
        "post",
        "/openai/v1/chat/completions",
        "OpenAI-compatible chat",
        None,
        None,
    ),
    (
        "post",
        "/openai/v1/embeddings",
        "OpenAI-compatible embeddings",
        None,
        None,
    ),
];

fn schemas() -> Map<String, Value> {
    fn add<T: JsonSchema>(map: &mut Map<String, Value>) {
        let mut generator = schemars::generate::SchemaSettings::openapi3().into_generator();
        let schema = generator.root_schema_for::<T>();
        let mut value = serde_json::to_value(schema).unwrap_or(Value::Null);
        if let Some(object) = value.as_object_mut() {
            object.remove("$schema");
            if let Some(Value::Object(defs)) = object.remove("components")
                && let Some(Value::Object(nested)) = defs.get("schemas")
            {
                for (name, nested) in nested {
                    map.entry(name.clone()).or_insert_with(|| nested.clone());
                }
            }
        }
        map.insert(T::schema_name().into_owned(), value);
    }
    let mut map = Map::new();
    add::<p::ServerInfo>(&mut map);
    add::<p::ServerStatus>(&mut map);
    add::<p::ServerSettings>(&mut map);
    add::<p::UpdateServerSettings>(&mut map);
    add::<p::ViewLink>(&mut map);
    add::<p::PairRequest>(&mut map);
    add::<p::PairResponse>(&mut map);
    add::<p::CreatePairingCode>(&mut map);
    add::<p::PairingCode>(&mut map);
    add::<p::User>(&mut map);
    add::<p::UpdateUser>(&mut map);
    add::<p::CreateApiToken>(&mut map);
    add::<p::CreatedApiToken>(&mut map);
    add::<p::Space>(&mut map);
    add::<p::CreateSpace>(&mut map);
    add::<p::UpdateSpace>(&mut map);
    add::<p::Member>(&mut map);
    add::<p::UpdateMember>(&mut map);
    add::<p::CreateInvitation>(&mut map);
    add::<p::CreatedInvitation>(&mut map);
    add::<p::AcceptInvitation>(&mut map);
    add::<p::PutKeyGrants>(&mut map);
    add::<p::ResourceShare>(&mut map);
    add::<p::CreateResourceShare>(&mut map);
    add::<p::Comment>(&mut map);
    add::<p::CreateComment>(&mut map);
    add::<p::PushChanges>(&mut map);
    add::<p::PushResult>(&mut map);
    add::<p::PullResult>(&mut map);
    add::<p::CreateFile>(&mut map);
    add::<p::FileInfo>(&mut map);
    add::<p::CreateJob>(&mut map);
    add::<p::Job>(&mut map);
    add::<p::SearchRequest>(&mut map);
    add::<p::Event>(&mut map);
    add::<p::CreatePublication>(&mut map);
    add::<p::CreatedPublication>(&mut map);
    add::<p::UpdatePublication>(&mut map);
    add::<p::Publication>(&mut map);
    add::<p::ResolveReport>(&mut map);
    add::<p::Report>(&mut map);
    add::<p::CreateWebhook>(&mut map);
    add::<p::CreatedWebhook>(&mut map);
    add::<p::UpdateWebhook>(&mut map);
    add::<p::Webhook>(&mut map);
    add::<p::WebhookPayload>(&mut map);
    add::<p::CreateDestination>(&mut map);
    add::<p::Destination>(&mut map);
    add::<p::McpApproval>(&mut map);
    add::<p::ApproveMcp>(&mut map);
    add::<p::ApiError>(&mut map);
    map
}

fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

pub fn document(version: &str) -> Value {
    let mut paths = Map::new();
    for (method, path, summary, request, response) in OPERATIONS {
        let parameters: Vec<Value> = path
            .split('/')
            .filter_map(|part| part.strip_prefix('{')?.strip_suffix('}'))
            .map(|name| json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }))
            .collect();
        let mut operation = json!({
            "summary": summary,
            "responses": {
                "200": match response {
                    Some(name) => json!({ "description": "OK", "content": { "application/json": { "schema": reference(name) } } }),
                    None => json!({ "description": "OK" }),
                },
                "default": { "description": "Error", "content": { "application/json": { "schema": reference("ApiError") } } },
            },
        });
        if !parameters.is_empty() {
            operation["parameters"] = Value::Array(parameters);
        }
        if let Some(name) = request {
            operation["requestBody"] = json!({
                "required": true,
                "content": { "application/json": { "schema": reference(name) } },
            });
        }
        let entry = paths
            .entry(path.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        entry[*method] = operation;
    }
    json!({
        "openapi": "3.0.3",
        "info": {
            "title": "Librelog server API",
            "version": version,
            "description": format!("API {}.{}. Authenticate with `Authorization: Bearer <token>`: a paired device's token, a personal token or an MCP client's OAuth token.", p::API_MAJOR, p::API_MINOR),
            "license": { "name": "AGPL-3.0-or-later" },
        },
        "components": {
            "schemas": schemas(),
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } },
        },
        "security": [{ "bearer": [] }],
        "paths": paths,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_reference_resolves() {
        let document = super::document("test");
        let schemas = document["components"]["schemas"].as_object().unwrap();
        let text = document.to_string();
        for part in text.split("#/components/schemas/").skip(1) {
            let name: String = part.chars().take_while(|c| *c != '"').collect();
            assert!(schemas.contains_key(&name), "missing schema {name}");
        }
    }
}
