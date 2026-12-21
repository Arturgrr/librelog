//! The public pages of published links: the only web pages the server has.
//!
//! Served apart from the API, ideally on its own domain, and reading only
//! what was published. Views are counted without cookies: a visitor is a
//! salted hash of address, browser and day, kept as a count only.

use std::time::Duration;

use anlg_server_protocol::{Chapter, Comment, CreateComment, CreateReport, Transcript};
use axum::extract::{Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json, Router, routing::get, routing::post};
use serde::Deserialize;
use sqlx::Row;

use crate::policy::Branding;
use crate::util::{b64, hmac_sha256, html_escape, new_id, now_ms, sha256_hex, verify_password};
use crate::{AppState, Error, Result};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(|| async { Html(HOME) }))
        .route("/healthz", get(|| async { "ok" }))
        .route("/.well-known/librelog-domain/{token}", get(domain_check))
        .route("/{slug}", get(page))
        .route("/{slug}/unlock", post(unlock))
        .route("/{slug}/media", get(media))
        .route("/{slug}/download", get(download))
        .route("/{slug}/poster.jpg", get(poster))
        .route("/{slug}/captions.vtt", get(captions))
        .route("/{slug}/hls/{file}", get(hls))
        .route("/{slug}/comments", get(list_comments).post(add_comment))
        .route("/{slug}/report", post(report))
        .with_state(state)
}

const HOME: &str = "<!doctype html><meta charset=utf-8><title>Librelog</title><body style=\"font:16px system-ui;margin:4rem auto;max-width:32rem;color:#333\"><p>Links shared with Librelog open here.</p>";

struct Shown {
    id: String,
    slug: String,
    kind: String,
    mime: String,
    title: Option<String>,
    summary: Option<String>,
    chapters: Vec<Chapter>,
    transcript: Option<Transcript>,
    duration_ms: Option<i64>,
    has_hls: bool,
    has_captions: bool,
    has_poster: bool,
    allow_download: bool,
    allow_comments: bool,
    password_hash: Option<String>,
    /// Only members of the link's space open it, through a key the app asks for.
    members_only: bool,
    status: String,
}

impl Shown {
    fn locked(&self) -> bool {
        self.password_hash.is_some() || self.members_only
    }
}

fn host(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// A publication as the public may see it, or the reason it cannot.
async fn shown(
    state: &AppState,
    headers: &HeaderMap,
    slug: &str,
) -> Result<(Shown, Option<Branding>)> {
    let branding = state.policy.branding_for_host(state, &host(headers)).await;
    let row = sqlx::query("SELECT * FROM publications WHERE slug = $1")
        .bind(slug)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("link"))?;
    let user_id: String = row.get("user_id");
    if branding.as_ref().is_some_and(|b| b.user_id != user_id) {
        return Err(Error::not_found("link"));
    }
    let status: String = row.get("status");
    let revoked: Option<i64> = row.get("revoked_at");
    let expires: Option<i64> = row.get("expires_at");
    if status == "taken_down" {
        return Err(Error::gone("This link was taken down."));
    }
    if revoked.is_some() || expires.is_some_and(|e| e < now_ms()) {
        return Err(Error::gone("This link has expired or was turned off."));
    }
    let id: String = row.get("id");
    let max_views: Option<i64> = row.get("max_views");
    if let Some(max) = max_views {
        let views: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM publication_views WHERE publication_id = $1")
                .bind(&id)
                .fetch_one(state.db.pool())
                .await?;
        if views >= max {
            return Err(Error::gone("This link reached its view limit."));
        }
    }
    let chapters: String = row.get("chapters");
    let transcript: Option<String> = row.get("transcript");
    let flag = |name: &str| row.get::<i64, _>(name) != 0;
    Ok((
        Shown {
            id,
            slug: slug.to_string(),
            kind: row.get("kind"),
            mime: row.get("mime"),
            title: row.get("title"),
            summary: row.get("summary"),
            chapters: serde_json::from_str(&chapters).unwrap_or_default(),
            transcript: transcript.and_then(|t| serde_json::from_str(&t).ok()),
            duration_ms: row.get("duration_ms"),
            has_hls: flag("has_hls"),
            has_captions: flag("has_captions"),
            has_poster: flag("has_poster"),
            allow_download: flag("allow_download"),
            allow_comments: flag("allow_comments"),
            password_hash: row.get("password_hash"),
            members_only: row.get::<String, _>("audience") == "members",
            status,
        },
        branding,
    ))
}

async fn link_secret(state: &AppState) -> Result<Vec<u8>> {
    if let Some(secret) = state.db.setting("link_secret").await? {
        return Ok(secret.into_bytes());
    }
    let secret = b64(&crate::util::random_bytes::<32>());
    state.db.set_setting("link_secret", &secret).await?;
    Ok(secret.into_bytes())
}

/// A key that unlocks a password-protected link for twelve hours, carried
/// in the URL so no cookie is needed.
pub(crate) async fn unlock_key(state: &AppState, slug: &str, expires: i64) -> Result<String> {
    let mac = hmac_sha256(
        &link_secret(state).await?,
        format!("{slug}:{expires}").as_bytes(),
    );
    Ok(format!("{expires}.{}", b64(&mac[..18])))
}

pub(crate) async fn key_valid(state: &AppState, slug: &str, key: Option<&str>) -> bool {
    let Some((expires, _)) = key.and_then(|k| k.split_once('.')) else {
        return false;
    };
    let Ok(expires) = expires.parse::<i64>() else {
        return false;
    };
    if expires < now_ms() {
        return false;
    }
    match unlock_key(state, slug, expires).await {
        Ok(expected) => {
            crate::util::constant_eq(expected.as_bytes(), key.unwrap_or_default().as_bytes())
        }
        Err(_) => false,
    }
}

#[derive(Deserialize)]
struct KeyQuery {
    k: Option<String>,
}

async fn gate(state: &AppState, shown: &Shown, key: Option<&str>) -> Result<()> {
    if shown.locked() && !key_valid(state, &shown.slug, key).await {
        return Err(Error::forbidden(if shown.members_only {
            "This link is for members of its space: open it from the Librelog app."
        } else {
            "This link needs its password."
        }));
    }
    if shown.status != "ready" {
        return Err(Error::new(
            StatusCode::ACCEPTED,
            "processing",
            "Still processing.",
        ));
    }
    Ok(())
}

async fn count_view(state: &AppState, parts: &Parts, publication_id: &str) -> Result<()> {
    let ip = crate::auth::client_ip(state, parts)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    let agent = parts
        .headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // Link-preview bots fetch the page too; they are not viewers.
    let bot = [
        "bot",
        "facebookexternalhit",
        "WhatsApp",
        "Slack",
        "Discord",
        "TelegramBot",
        "preview",
    ]
    .iter()
    .any(|b| agent.contains(b));
    if bot {
        return Ok(());
    }
    let day = now_ms() / 86_400_000;
    let secret = link_secret(state).await?;
    let visitor = sha256_hex(
        [
            secret.as_slice(),
            ip.as_bytes(),
            agent.as_bytes(),
            &day.to_le_bytes(),
        ]
        .concat(),
    );
    sqlx::query(
        "INSERT INTO publication_views (publication_id, visitor, day) VALUES ($1, $2, $3)
         ON CONFLICT (publication_id, visitor, day) DO NOTHING",
    )
    .bind(publication_id)
    .bind(visitor)
    .bind(day)
    .execute(state.db.pool())
    .await?;
    Ok(())
}

fn error_page(error: &Error) -> Response {
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Librelog</title>\
         <body style=\"font:16px system-ui;margin:4rem auto;max-width:32rem;color:#333\"><p>{}</p>",
        html_escape(&error.message)
    );
    (error.status, Html(body)).into_response()
}

async fn page(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<KeyQuery>,
    parts: Parts,
) -> Response {
    match render_page(&state, &slug, query.k.as_deref(), &parts).await {
        Ok(response) => response,
        Err(error) => error_page(&error),
    }
}

async fn base_url(state: &AppState, headers: &HeaderMap) -> String {
    match state.policy.branding_for_host(state, &host(headers)).await {
        Some(_) => format!("https://{}", host(headers)),
        None => state
            .public_base()
            .await
            .unwrap_or_else(|| format!("https://{}", host(headers))),
    }
}

async fn render_page(
    state: &AppState,
    slug: &str,
    key: Option<&str>,
    parts: &Parts,
) -> Result<Response> {
    let (shown, branding) = shown(state, &parts.headers, slug).await?;
    if shown.members_only && !key_valid(state, slug, key).await {
        return Err(Error::forbidden(
            "This link is for members of its space. Open it from the Librelog app, signed in.",
        ));
    }
    if shown.password_hash.is_some() && !key_valid(state, slug, key).await {
        return Ok(Html(password_page(slug, false)).into_response());
    }
    if shown.status == "processing" || shown.status == "uploading" {
        return Ok(Html(format!(
            "<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=5><title>Librelog</title>\
             <body style=\"font:16px system-ui;margin:4rem auto;max-width:32rem;color:#333\"><p>Preparing {} — this page reloads by itself.</p>",
            html_escape(shown.title.as_deref().unwrap_or("the recording"))
        ))
        .into_response());
    }
    if shown.status != "ready" {
        return Err(Error::gone("This recording could not be prepared."));
    }
    count_view(state, parts, &shown.id).await?;
    let base = base_url(state, &parts.headers).await;
    let suffix = key
        .map(|k| {
            format!(
                "?k={}",
                url::form_urlencoded::byte_serialize(k.as_bytes()).collect::<String>()
            )
        })
        .unwrap_or_default();
    Ok(Html(render(&shown, branding.as_ref(), &base, &suffix)).into_response())
}

fn password_page(slug: &str, wrong: bool) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Librelog</title>\
         <body style=\"font:16px system-ui;margin:4rem auto;max-width:24rem;color:#333\">\
         <form method=post action=\"/{slug}/unlock\"><p>{}</p>\
         <input type=password name=password autofocus required style=\"width:100%;padding:.6rem;font:inherit\">\
         <button style=\"margin-top:.8rem;padding:.6rem 1rem;font:inherit\">Open</button></form>",
        if wrong {
            "Wrong password. Try again."
        } else {
            "This link has a password."
        },
        slug = html_escape(slug)
    )
}

#[derive(Deserialize)]
struct UnlockForm {
    password: String,
}

async fn unlock(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    parts: Parts,
    Form(form): Form<UnlockForm>,
) -> Response {
    let ip = crate::auth::client_ip(&state, &parts)
        .map(|i| i.to_string())
        .unwrap_or_default();
    if let Err(error) =
        state
            .limiter
            .check(&format!("unlock:{ip}:{slug}"), 10, Duration::from_secs(60))
    {
        return error_page(&error);
    }
    let result: Result<Response> = async {
        let (shown, _) = shown(&state, &parts.headers, &slug).await?;
        if shown.members_only {
            return Err(Error::forbidden(
                "This link is for members of its space. Open it from the Librelog app, signed in.",
            ));
        }
        match &shown.password_hash {
            Some(hash) if verify_password(&form.password, hash) => {
                let key = unlock_key(&state, &slug, now_ms() + 12 * 3_600_000).await?;
                Ok(Redirect::to(&format!("/{slug}?k={key}")).into_response())
            }
            Some(_) => Ok(Html(password_page(&slug, true)).into_response()),
            None => Ok(Redirect::to(&format!("/{slug}")).into_response()),
        }
    }
    .await;
    result.unwrap_or_else(|e| error_page(&e))
}

fn ms_label(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn render(shown: &Shown, branding: Option<&Branding>, base: &str, suffix: &str) -> String {
    let title = shown
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Librelog".into());
    let summary = shown.summary.clone().unwrap_or_default();
    let url = format!("{base}/{}", shown.slug);
    let brand = branding
        .and_then(|b| b.name.clone())
        .unwrap_or_else(|| "Librelog".into());
    let accent = branding
        .and_then(|b| b.color.clone())
        .filter(|c| {
            c.len() <= 9 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
        })
        .unwrap_or_else(|| "#111827".into());
    let media = format!("/{}/media{suffix}", shown.slug);
    let poster = shown
        .has_poster
        .then(|| format!("/{}/poster.jpg{suffix}", shown.slug));
    let mut og = format!(
        "<meta property=\"og:title\" content=\"{t}\"><meta property=\"og:url\" content=\"{u}\">\
         <meta property=\"og:site_name\" content=\"{b}\"><meta name=\"description\" content=\"{d}\">\
         <meta property=\"og:description\" content=\"{d}\">",
        t = html_escape(&title),
        u = html_escape(&url),
        b = html_escape(&brand),
        d = html_escape(&summary)
    );
    // Previews only for open links: a password-protected one shows nothing.
    if !shown.locked() {
        if let Some(poster) = &poster {
            og.push_str(&format!(
                "<meta property=\"og:image\" content=\"{base}{poster}\"><meta name=\"twitter:card\" content=\"summary_large_image\"><meta name=\"twitter:image\" content=\"{base}{poster}\">"
            ));
        }
        match shown.kind.as_str() {
            "video" => og.push_str(&format!(
                "<meta property=\"og:type\" content=\"video.other\"><meta property=\"og:video\" content=\"{base}{media}\"><meta property=\"og:video:type\" content=\"video/mp4\">"
            )),
            "image" | "gif" => og.push_str(&format!(
                "<meta property=\"og:image\" content=\"{base}{media}\"><meta name=\"twitter:card\" content=\"summary_large_image\">"
            )),
            _ => og.push_str("<meta property=\"og:type\" content=\"website\">"),
        }
    }
    let player = match shown.kind.as_str() {
        "video" => format!(
            "<video id=player controls playsinline preload=metadata{}>{}<source src=\"{media}\" type=\"video/mp4\">{}</video>",
            poster
                .as_ref()
                .map(|p| format!(" poster=\"{p}\""))
                .unwrap_or_default(),
            if shown.has_hls {
                format!(
                    "<source src=\"/{}/hls/master.m3u8{suffix}\" type=\"application/vnd.apple.mpegurl\">",
                    shown.slug
                )
            } else {
                String::new()
            },
            if shown.has_captions {
                format!(
                    "<track kind=captions src=\"/{}/captions.vtt{suffix}\" default>",
                    shown.slug
                )
            } else {
                String::new()
            },
        ),
        "audio" => format!("<audio id=player controls preload=metadata src=\"{media}\"></audio>"),
        _ => format!("<img src=\"{media}\" alt=\"{}\">", html_escape(&title)),
    };
    let chapters = if shown.chapters.is_empty() {
        String::new()
    } else {
        let items: String = shown
            .chapters
            .iter()
            .map(|c| {
                format!(
                    "<li><a href=\"#\" data-t=\"{}\">{}</a> {}</li>",
                    c.start_ms,
                    ms_label(c.start_ms),
                    html_escape(&c.title)
                )
            })
            .collect();
        format!("<section><h2>Chapters</h2><ol class=chapters>{items}</ol></section>")
    };
    let transcript = shown
        .transcript
        .as_ref()
        .filter(|t| !t.segments.is_empty())
        .map(|t| {
            let lines: String = t
                .segments
                .iter()
                .map(|s| {
                    format!(
                        "<p><a href=\"#\" data-t=\"{}\">{}</a> {}</p>",
                        s.start_ms,
                        ms_label(s.start_ms),
                        html_escape(&s.text)
                    )
                })
                .collect();
            format!("<section><h2>Transcript</h2><div class=transcript>{lines}</div></section>")
        })
        .unwrap_or_default();
    let download = if shown.allow_download {
        format!(
            "<a class=button href=\"/{}/download{suffix}\">Download</a>",
            shown.slug
        )
    } else {
        String::new()
    };
    let comments = if shown.allow_comments {
        format!(
            "<section><h2>Comments</h2><div id=comments></div>\
             <form id=comment><input name=name placeholder=\"Your name\" maxlength=80 required>\
             <textarea name=body placeholder=\"Comment{}\" maxlength=2000 required></textarea>\
             <button>Post</button></form></section>",
            if matches!(shown.kind.as_str(), "video" | "audio") {
                " (posted at the current moment)"
            } else {
                ""
            }
        )
    } else {
        String::new()
    };
    let duration = shown.duration_ms.map(ms_label).unwrap_or_default();
    format!(
        r##"<!doctype html><html><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>{title_html}</title>{og}
<style>
:root{{color-scheme:light dark;--accent:{accent}}}
body{{margin:0;font:15px/1.5 Inter,system-ui,sans-serif;background:#fafafa;color:#1f2937}}
@media (prefers-color-scheme:dark){{body{{background:#0b0b0c;color:#e5e7eb}}section,.card{{border-color:#27272a!important}}}}
main{{max-width:960px;margin:0 auto;padding:24px}}
header{{display:flex;justify-content:space-between;align-items:center;gap:12px;margin-bottom:16px}}
h1{{font-size:20px;margin:0}} h2{{font-size:14px;text-transform:uppercase;letter-spacing:.04em;color:#6b7280;margin:0 0 8px}}
video,img,audio{{width:100%;border-radius:12px;background:#000;max-height:75vh}}
img{{object-fit:contain}} audio{{background:none}}
section{{margin-top:20px;border-top:1px solid #e5e7eb;padding-top:16px}}
.meta{{color:#6b7280;font-size:13px}} a{{color:inherit}} a[data-t]{{font-variant-numeric:tabular-nums;color:#6b7280;text-decoration:none;margin-right:6px}}
.transcript{{max-height:320px;overflow:auto}} .transcript p{{margin:4px 0}}
.button,button{{background:var(--accent);color:#fff;border:0;border-radius:8px;padding:8px 14px;font:inherit;text-decoration:none;cursor:pointer}}
form#comment{{display:grid;gap:8px;margin-top:8px}} input,textarea{{font:inherit;padding:8px;border-radius:8px;border:1px solid #d1d5db;background:transparent;color:inherit}}
.comment{{margin:6px 0}} footer{{margin-top:32px;font-size:12px;color:#9ca3af;display:flex;justify-content:space-between}}
</style></head><body><main>
<header><div><h1>{title_html}</h1><div class=meta>{duration}</div></div>{download}</header>
{player}
{summary_html}{chapters}{transcript}{comments}
<footer><span>{brand_html}</span><a href="#" id=report>Report this content</a></footer>
</main>
<script>
const slug={slug_json},suffix={suffix_json};
const player=document.getElementById('player');
document.querySelectorAll('a[data-t]').forEach(a=>a.addEventListener('click',e=>{{e.preventDefault();if(player){{player.currentTime=+a.dataset.t/1000;player.play()}}}}));
function label(ms){{const s=Math.floor(ms/1000);return Math.floor(s/60)+':'+String(s%60).padStart(2,'0')}}
async function load(){{const box=document.getElementById('comments');if(!box)return;const r=await fetch('/'+slug+'/comments'+suffix);if(!r.ok)return;box.textContent='';
for(const c of await r.json()){{const d=document.createElement('div');d.className='comment';
if(c.atMs!=null){{const a=document.createElement('a');a.href='#';a.dataset.t=c.atMs;a.textContent=label(c.atMs);a.onclick=e=>{{e.preventDefault();if(player){{player.currentTime=c.atMs/1000;player.play()}}}};d.append(a)}}
const b=document.createElement('b');b.textContent=c.authorName+': ';d.append(b,document.createTextNode(c.body));box.append(d)}}}}
const form=document.getElementById('comment');
if(form)form.addEventListener('submit',async e=>{{e.preventDefault();const f=new FormData(form);
const atMs=player&&player.currentTime?Math.round(player.currentTime*1000):null;
const r=await fetch('/'+slug+'/comments'+suffix,{{method:'POST',headers:{{'content-type':'application/json'}},body:JSON.stringify({{authorName:f.get('name'),body:f.get('body'),atMs}})}});
if(r.ok){{form.reset();load()}}else alert((await r.json()).error.message)}});
document.getElementById('report').addEventListener('click',async e=>{{e.preventDefault();const reason=prompt('Why should this be removed?');if(!reason)return;
const r=await fetch('/'+slug+'/report',{{method:'POST',headers:{{'content-type':'application/json'}},body:JSON.stringify({{reason}})}});
alert(r.ok?'Thank you. The report was sent.':'The report could not be sent.')}});
load();
</script></body></html>"##,
        title_html = html_escape(&title),
        summary_html = if summary.is_empty() {
            String::new()
        } else {
            format!("<section><p>{}</p></section>", html_escape(&summary))
        },
        brand_html = html_escape(&brand),
        slug_json = serde_json::to_string(&shown.slug).unwrap_or_default(),
        suffix_json = serde_json::to_string(suffix).unwrap_or_default(),
    )
}

async fn find_object(state: &AppState, prefix: &str, start: &str) -> Result<Option<(String, u64)>> {
    Ok(state
        .blobs
        .list(prefix)
        .await?
        .into_iter()
        .find(|(name, _)| {
            name.rsplit('/')
                .next()
                .is_some_and(|n| n.starts_with(start))
        }))
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "mp4" => "video/mp4",
        "m4a" => "audio/mp4",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "vtt" => "text/vtt; charset=utf-8",
        "m3u8" => "application/vnd.apple.mpegurl",
        "ts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

async fn serve_object(
    state: &AppState,
    key: &str,
    size: u64,
    headers: &HeaderMap,
    attachment: Option<&str>,
) -> Result<Response> {
    let size = size as i64;
    let mut out = HeaderMap::new();
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(key)),
    );
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=300"),
    );
    out.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    if let Some(name) = attachment
        && let Ok(value) = HeaderValue::from_str(&format!(
            "attachment; filename=\"{}\"",
            name.replace('"', "")
        ))
    {
        out.insert(header::CONTENT_DISPOSITION, value);
    }
    if let Some((start, end)) = crate::routes::files::parse_range(headers, size) {
        let bytes = state
            .blobs
            .get_range(key, start as u64..(end + 1) as u64)
            .await?;
        out.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).expect("ascii"),
        );
        return Ok((StatusCode::PARTIAL_CONTENT, out, bytes).into_response());
    }
    let stream = state.blobs.stream(key).await?;
    out.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&size.to_string()).expect("ascii"),
    );
    Ok((
        StatusCode::OK,
        out,
        axum::body::Body::from_stream(futures_util::StreamExt::map(stream, |r| {
            r.map_err(std::io::Error::other)
        })),
    )
        .into_response())
}

async fn asset(
    state: &AppState,
    headers: &HeaderMap,
    slug: &str,
    key: Option<&str>,
    name: &str,
    attachment: bool,
) -> Result<Response> {
    let (shown, _) = shown(state, headers, slug).await?;
    gate(state, &shown, key).await?;
    if attachment && !shown.allow_download {
        return Err(Error::forbidden("Downloads are off for this link."));
    }
    let prefix = crate::publish::public_prefix(&shown.id);
    let (object, size) = if name.contains('/') {
        let key = format!("{prefix}/{name}");
        let size = state.blobs.size(&key).await?;
        (key, size)
    } else {
        find_object(state, &prefix, name)
            .await?
            .ok_or_else(|| Error::not_found("file"))?
    };
    let download_name = attachment.then(|| {
        let ext = object.rsplit('.').next().unwrap_or("bin");
        let base = shown.title.clone().unwrap_or_else(|| shown.slug.clone());
        format!("{base}.{ext}")
    });
    let _ = &shown.mime;
    serve_object(state, &object, size, headers, download_name.as_deref()).await
}

async fn media(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    asset(&state, &headers, &slug, q.k.as_deref(), "media.", false).await
}

async fn download(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    asset(&state, &headers, &slug, q.k.as_deref(), "media.", true).await
}

async fn poster(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    asset(&state, &headers, &slug, q.k.as_deref(), "poster.jpg", false).await
}

async fn captions(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    asset(
        &state,
        &headers,
        &slug,
        q.k.as_deref(),
        "captions.vtt",
        false,
    )
    .await
}

async fn hls(
    State(state): State<AppState>,
    Path((slug, file)): Path<(String, String)>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    if file.contains('/') || file.contains("..") {
        return Err(Error::not_found("file"));
    }
    let response = asset(
        &state,
        &headers,
        &slug,
        q.k.as_deref(),
        &format!("hls/{file}"),
        false,
    )
    .await?;
    // Segment and playlist URLs inside a playlist must carry the key too.
    if let (Some(k), true) = (q.k, file.ends_with(".m3u8")) {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .map_err(Error::internal)?;
        let text = String::from_utf8_lossy(&bytes);
        let rewritten: String = text
            .lines()
            .map(|line| {
                if line.starts_with('#') || line.trim().is_empty() {
                    line.to_string()
                } else {
                    format!("{line}?k={k}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        return Ok((
            [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
            rewritten,
        )
            .into_response());
    }
    Ok(response)
}

async fn list_comments(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<Comment>>> {
    let (shown, _) = shown(&state, &headers, &slug).await?;
    gate(&state, &shown, q.k.as_deref()).await?;
    if !shown.allow_comments {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(
        crate::routes::spaces::comments_for(&state, "publication", &shown.id).await?,
    ))
}

async fn add_comment(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<KeyQuery>,
    parts: Parts,
    Json(body): Json<CreateComment>,
) -> Result<StatusCode> {
    let ip = crate::auth::client_ip(&state, &parts)
        .map(|i| i.to_string())
        .unwrap_or_default();
    state
        .limiter
        .check(&format!("comment:{ip}"), 10, Duration::from_secs(60))?;
    let (shown, _) = shown(&state, &parts.headers, &slug).await?;
    gate(&state, &shown, q.k.as_deref()).await?;
    if !shown.allow_comments {
        return Err(Error::forbidden("Comments are off for this link."));
    }
    let name = body.author_name.unwrap_or_default();
    let name = name.trim();
    let text = body.body.trim();
    if name.is_empty() || name.len() > 80 || text.is_empty() || text.len() > 2000 {
        return Err(Error::bad_request(
            "Add your name and a comment of up to 2,000 characters.",
        ));
    }
    sqlx::query(
        "INSERT INTO comments (id, target, target_id, author_name, at_ms, body, created_at)
         VALUES ($1, 'publication', $2, $3, $4, $5, $6)",
    )
    .bind(new_id())
    .bind(&shown.id)
    .bind(name)
    .bind(body.at_ms.filter(|ms| *ms >= 0))
    .bind(text)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(StatusCode::CREATED)
}

async fn report(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    parts: Parts,
    Json(body): Json<CreateReport>,
) -> Result<StatusCode> {
    let ip = crate::auth::client_ip(&state, &parts)
        .map(|i| i.to_string())
        .unwrap_or_default();
    state
        .limiter
        .check(&format!("report:{ip}"), 5, Duration::from_secs(60))?;
    let id: String = sqlx::query_scalar("SELECT id FROM publications WHERE slug = $1")
        .bind(&slug)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("link"))?;
    if body.reason.trim().is_empty() {
        return Err(Error::bad_request("Say why."));
    }
    crate::publish::create_report(
        &state,
        &id,
        body.reason.trim(),
        body.details.as_deref(),
        body.reporter_email.as_deref(),
    )
    .await?;
    state
        .db
        .record_error("report", &format!("A link was reported: /{slug}"))
        .await;
    Ok(StatusCode::ACCEPTED)
}

/// Answers the token of a custom domain pointed at this server, proving the
/// domain reaches it.
async fn domain_check(
    State(state): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<String> {
    let domain = host(&headers);
    let found: Option<String> =
        sqlx::query_scalar("SELECT token FROM custom_domains WHERE domain = $1 AND token = $2")
            .bind(&domain)
            .bind(&token)
            .fetch_optional(state.db.pool())
            .await?;
    found.ok_or_else(|| Error::not_found("domain"))
}
