//! Sends meetings straight to Notion: each meeting becomes a page in a database (or under a
//! page) the user picks, with the summary and, in a collapsed toggle, the transcript.
//!
//! Needs a Notion integration secret and a database or page shared with that integration.
//! Nothing is sent until both are saved in Settings.

pub mod client;
pub mod page;

use log::{info, warn};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_store::StoreExt;

use crate::state::AppState;
use crate::webhook::meeting_content;

use client::{CreatedPage, NotionClient};
use page::{parse_notion_id, Parent};

const STORE_FILE: &str = "notion_preferences.json";
const STORE_KEY: &str = "preferences";
const KIND_DATA_SOURCE: &str = "data_source";
const KIND_PAGE: &str = "page";

/// Emitted after every delivery of a meeting to Notion, automatic or manual.
pub const DELIVERY_EVENT: &str = "notion-delivery";

/// Everything saved on disk, including the integration secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredSettings {
    #[serde(default)]
    token: String,
    /// `data_source` or `page`; empty until a destination is connected.
    #[serde(default)]
    parent_kind: String,
    #[serde(default)]
    parent_id: String,
    /// The destination's title in Notion when it was connected.
    #[serde(default)]
    parent_name: String,
    /// The link or ID the user pasted, shown back in Settings.
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    send_on_summary: bool,
    #[serde(default = "default_true")]
    include_transcript: bool,
}

fn default_true() -> bool {
    true
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            token: String::new(),
            parent_kind: String::new(),
            parent_id: String::new(),
            parent_name: String::new(),
            target: String::new(),
            send_on_summary: true,
            include_transcript: true,
        }
    }
}

impl StoredSettings {
    fn parent(&self) -> Option<Parent> {
        if self.token.is_empty() || self.parent_id.is_empty() {
            return None;
        }
        match self.parent_kind.as_str() {
            KIND_DATA_SOURCE => Some(Parent::DataSource(self.parent_id.clone())),
            KIND_PAGE => Some(Parent::Page(self.parent_id.clone())),
            _ => None,
        }
    }
}

/// What the UI is told: the settings without the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotionSettings {
    /// A secret and a destination are saved; meetings can be sent.
    pub connected: bool,
    /// `data_source` (a database) or `page`; `None` when not connected.
    pub parent_kind: Option<String>,
    pub parent_name: String,
    pub target: String,
    pub send_on_summary: bool,
    pub include_transcript: bool,
}

impl From<&StoredSettings> for NotionSettings {
    fn from(stored: &StoredSettings) -> Self {
        let connected = stored.parent().is_some();
        Self {
            connected,
            parent_kind: connected.then(|| stored.parent_kind.clone()),
            parent_name: if connected { stored.parent_name.clone() } else { String::new() },
            target: if connected { stored.target.clone() } else { String::new() },
            send_on_summary: stored.send_on_summary,
            include_transcript: stored.include_transcript,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NotionDelivery {
    /// A link to the new page, when Notion returned one.
    pub page_url: Option<String>,
    /// The page was created without the transcript because Notion rejected it with the transcript.
    pub transcript_omitted: bool,
}

#[derive(Debug, Clone, Serialize)]
struct DeliveryOutcome {
    meeting_id: String,
    /// Sent because a summary finished, not because the user pressed a button.
    automatic: bool,
    ok: bool,
    error: Option<String>,
    page_url: Option<String>,
    transcript_omitted: bool,
}

fn load<R: Runtime>(app: &AppHandle<R>) -> StoredSettings {
    let Ok(store) = app.store(STORE_FILE) else {
        return StoredSettings::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn save<R: Runtime>(app: &AppHandle<R>, settings: &StoredSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|error| format!("Failed to open Notion settings: {error}"))?;
    let value =
        serde_json::to_value(settings).map_err(|error| format!("Failed to save Notion settings: {error}"))?;
    store.set(STORE_KEY, value);
    store.save().map_err(|error| format!("Failed to save Notion settings: {error}"))
}

async fn deliver_meeting(pool: &SqlitePool, settings: &StoredSettings, meeting_id: &str) -> Result<CreatedPage, String> {
    let parent = settings
        .parent()
        .ok_or_else(|| "Connect Notion in Settings first".to_string())?;
    let content = meeting_content(pool, meeting_id).await?;
    if content.summary_markdown.is_none() && content.rows.is_empty() {
        return Err("This meeting has no summary or transcript to send yet".to_string());
    }
    let recorded = content
        .created_at
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let client = NotionClient::new(&settings.token).map_err(|error| error.to_string())?;
    client
        .send_meeting(&parent, &content, &recorded, settings.include_transcript)
        .await
        .map_err(|error| error.to_string())
}

fn report<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, automatic: bool, result: &Result<CreatedPage, String>) {
    match result {
        Ok(page) => info!(
            "Notion page created for meeting_id={} (transcript_omitted={})",
            meeting_id, page.transcript_omitted
        ),
        Err(error) => warn!("Sending meeting_id={} to Notion failed: {}", meeting_id, error),
    }
    let _ = app.emit(
        DELIVERY_EVENT,
        DeliveryOutcome {
            meeting_id: meeting_id.to_string(),
            automatic,
            ok: result.is_ok(),
            error: result.as_ref().err().cloned(),
            page_url: result.as_ref().ok().and_then(|page| page.url.clone()),
            transcript_omitted: result.as_ref().is_ok_and(|page| page.transcript_omitted),
        },
    );
}

/// Called when a summary has been saved. Creates the Notion page in the background when Notion
/// is connected and automatic sending is on; never delays or fails the summary itself.
pub fn notify_summary_completed<R: Runtime>(app: &AppHandle<R>, pool: &SqlitePool, meeting_id: &str) {
    let settings = load(app);
    if !settings.send_on_summary || settings.parent().is_none() {
        return;
    }
    let app = app.clone();
    let pool = pool.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let result = deliver_meeting(&pool, &settings, &meeting_id).await;
        report(&app, &meeting_id, true, &result);
    });
}

#[tauri::command]
pub async fn get_notion_settings<R: Runtime>(app: AppHandle<R>) -> Result<NotionSettings, String> {
    Ok(NotionSettings::from(&load(&app)))
}

/// Checks that `token` can see the database or page in `target`, then saves both.
/// Leave `token` empty to keep the saved secret and only change the destination.
#[tauri::command]
pub async fn connect_notion<R: Runtime>(
    app: AppHandle<R>,
    token: Option<String>,
    target: String,
) -> Result<NotionSettings, String> {
    let mut settings = load(&app);
    let token = match token.as_deref().map(str::trim).filter(|token| !token.is_empty()) {
        Some(token) => token.to_string(),
        None if !settings.token.is_empty() => settings.token.clone(),
        None => return Err("Paste your Notion integration secret".to_string()),
    };
    let id = parse_notion_id(&target)?;
    let client = NotionClient::new(&token).map_err(|error| error.to_string())?;
    let found = client.resolve_target(&id).await.map_err(|error| error.to_string())?;

    let (kind, parent_id) = match found.parent {
        Parent::DataSource(id) => (KIND_DATA_SOURCE, id),
        Parent::Page(id) => (KIND_PAGE, id),
    };
    settings.token = token;
    settings.parent_kind = kind.to_string();
    settings.parent_id = parent_id;
    settings.parent_name = found.name;
    settings.target = target.trim().to_string();
    save(&app, &settings)?;
    info!("Notion connected (destination kind: {})", kind);
    Ok(NotionSettings::from(&settings))
}

#[tauri::command]
pub async fn set_notion_options<R: Runtime>(
    app: AppHandle<R>,
    send_on_summary: bool,
    include_transcript: bool,
) -> Result<NotionSettings, String> {
    let mut settings = load(&app);
    settings.send_on_summary = send_on_summary;
    settings.include_transcript = include_transcript;
    save(&app, &settings)?;
    Ok(NotionSettings::from(&settings))
}

/// Forgets the secret and the destination. Pages already created in Notion are not touched.
#[tauri::command]
pub async fn disconnect_notion<R: Runtime>(app: AppHandle<R>) -> Result<NotionSettings, String> {
    let previous = load(&app);
    let settings = StoredSettings {
        send_on_summary: previous.send_on_summary,
        include_transcript: previous.include_transcript,
        ..StoredSettings::default()
    };
    save(&app, &settings)?;
    info!("Notion disconnected");
    Ok(NotionSettings::from(&settings))
}

/// Creates a Notion page for one meeting now.
#[tauri::command]
pub async fn send_meeting_to_notion<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
) -> Result<NotionDelivery, String> {
    let settings = load(&app);
    let result = deliver_meeting(state.db_manager.pool(), &settings, &meeting_id).await;
    report(&app, &meeting_id, false, &result);
    result.map(|page| NotionDelivery { page_url: page.url, transcript_omitted: page.transcript_omitted })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> StoredSettings {
        StoredSettings {
            token: "ntn_secret".to_string(),
            parent_kind: KIND_DATA_SOURCE.to_string(),
            parent_id: "ds-1".to_string(),
            parent_name: "Meetings".to_string(),
            target: "https://www.notion.so/Meetings-0123456789abcdef0123456789abcdef".to_string(),
            send_on_summary: false,
            include_transcript: true,
        }
    }

    #[test]
    fn nothing_is_connected_by_default() {
        let settings = StoredSettings::default();
        assert_eq!(settings.parent(), None);
        let view = NotionSettings::from(&settings);
        assert!(!view.connected);
        assert_eq!(view.parent_kind, None);
        assert!(view.send_on_summary && view.include_transcript);
    }

    #[test]
    fn the_view_describes_the_destination_and_never_carries_the_secret() {
        let stored = connected();
        assert_eq!(stored.parent(), Some(Parent::DataSource("ds-1".to_string())));
        let view = NotionSettings::from(&stored);
        assert!(view.connected);
        assert_eq!(view.parent_kind.as_deref(), Some("data_source"));
        assert_eq!(view.parent_name, "Meetings");
        assert!(!view.send_on_summary);

        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("ntn_secret") && !json.contains("token"), "{json}");
    }

    #[test]
    fn a_page_destination_and_incomplete_settings_are_told_apart() {
        let page = StoredSettings { parent_kind: KIND_PAGE.to_string(), ..connected() };
        assert_eq!(page.parent(), Some(Parent::Page("ds-1".to_string())));

        for broken in [
            StoredSettings { token: String::new(), ..connected() },
            StoredSettings { parent_id: String::new(), ..connected() },
            StoredSettings { parent_kind: "database".to_string(), ..connected() },
        ] {
            assert_eq!(broken.parent(), None);
            let view = NotionSettings::from(&broken);
            assert!(!view.connected);
            assert!(view.parent_name.is_empty() && view.target.is_empty());
        }
    }

    #[test]
    fn settings_saved_by_an_older_build_fill_in_defaults() {
        let stored: StoredSettings = serde_json::from_value(serde_json::json!({ "token": "ntn_x" })).unwrap();
        assert!(stored.send_on_summary && stored.include_transcript);
        assert_eq!(stored.parent(), None);
    }
}
