//! Outgoing webhook: posts a meeting's summary and transcript to a URL the user configures.
//!
//! Nothing is sent until a URL is saved in Settings. Requests go straight from this machine to
//! that URL, either automatically when a summary finishes or when the user asks for a meeting
//! to be sent.

pub mod delivery;
pub mod payload;

use chrono::Utc;
use log::{info, warn};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_store::StoreExt;

use crate::database::models::Transcript;
use crate::database::repositories::{
    meeting::MeetingsRepository,
    speaker::{speaker_label, SpeakersRepository},
    summary::SummaryProcessesRepository,
};
use crate::state::AppState;
use crate::summary::commands::exportable_summary_markdown;

use delivery::post_payload;
use payload::{
    build_payload, parse_webhook_url, sample_payload, MeetingContent, TranscriptRow, EVENT_MEETING_SENT,
    EVENT_SUMMARY_COMPLETED,
};

const STORE_FILE: &str = "webhook_preferences.json";
const STORE_KEY: &str = "preferences";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Emitted after every delivery of a meeting, automatic or manual.
pub const DELIVERY_EVENT: &str = "webhook-delivery";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookPreferences {
    /// Where to POST. Empty means the webhook is off.
    #[serde(default)]
    pub url: String,
    /// Send each meeting automatically when its summary finishes generating.
    #[serde(default = "default_true")]
    pub send_on_summary: bool,
    /// Send the transcript along with the summary.
    #[serde(default = "default_true")]
    pub include_transcript: bool,
}

fn default_true() -> bool {
    true
}

impl Default for WebhookPreferences {
    fn default() -> Self {
        Self { url: String::new(), send_on_summary: true, include_transcript: true }
    }
}

#[derive(Debug, Clone, Serialize)]
struct DeliveryOutcome {
    meeting_id: String,
    /// Sent because a summary finished, not because the user pressed a button.
    automatic: bool,
    ok: bool,
    error: Option<String>,
}

/// The saved preferences; the defaults (webhook off) when none are saved or the store is unavailable.
pub fn load_preferences<R: Runtime>(app: &AppHandle<R>) -> WebhookPreferences {
    let Ok(store) = app.store(STORE_FILE) else {
        return WebhookPreferences::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn save_preferences<R: Runtime>(app: &AppHandle<R>, preferences: &WebhookPreferences) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|error| format!("Failed to open webhook settings: {error}"))?;
    let value = serde_json::to_value(preferences)
        .map_err(|error| format!("Failed to save webhook settings: {error}"))?;
    store.set(STORE_KEY, value);
    store.save().map_err(|error| format!("Failed to save webhook settings: {error}"))
}

/// Reads what any destination needs about one meeting: title, dates, summary and labelled transcript.
pub(crate) async fn meeting_content(pool: &SqlitePool, meeting_id: &str) -> Result<MeetingContent, String> {
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|error| format!("Failed to read the meeting: {error}"))?
        .ok_or_else(|| "Meeting not found".to_string())?;

    let summary_markdown = SummaryProcessesRepository::get_summary_data(pool, meeting_id)
        .await
        .map_err(|error| format!("Failed to read the summary: {error}"))?
        .and_then(|process| process.result)
        .and_then(|result| exportable_summary_markdown(&result));

    let transcripts =
        sqlx::query_as::<_, Transcript>("SELECT * FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time")
            .bind(meeting_id)
            .fetch_all(pool)
            .await
            .map_err(|error| format!("Failed to read the transcript: {error}"))?;
    let labels = SpeakersRepository::labels(pool, meeting_id)
        .await
        .map_err(|error| format!("Failed to read the speakers: {error}"))?;

    let rows = transcripts
        .into_iter()
        .map(|row| TranscriptRow {
            speaker: row
                .speaker
                .map(|key| labels.get(&key).cloned().unwrap_or_else(|| speaker_label(&key, None))),
            text: row.transcript,
            timestamp: row.timestamp,
            start_seconds: row.audio_start_time,
            end_seconds: row.audio_end_time,
        })
        .collect();

    Ok(MeetingContent {
        id: meeting.id,
        title: meeting.title,
        created_at: meeting.created_at.0,
        updated_at: meeting.updated_at.0,
        summary_markdown,
        rows,
    })
}

async fn deliver_meeting(
    pool: &SqlitePool,
    preferences: &WebhookPreferences,
    meeting_id: &str,
    event: &str,
) -> Result<u16, String> {
    let url = parse_webhook_url(&preferences.url)?;
    let content = meeting_content(pool, meeting_id).await?;
    if content.summary_markdown.is_none() && content.rows.is_empty() {
        return Err("This meeting has no summary or transcript to send yet".to_string());
    }
    let payload = build_payload(event, APP_VERSION, content, preferences.include_transcript, Utc::now());
    post_payload(&url, &payload).await
}

fn report<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, automatic: bool, result: &Result<u16, String>) {
    match result {
        Ok(status) => info!("Webhook delivered for meeting_id={} (HTTP {})", meeting_id, status),
        Err(error) => warn!("Webhook delivery failed for meeting_id={}: {}", meeting_id, error),
    }
    let _ = app.emit(
        DELIVERY_EVENT,
        DeliveryOutcome {
            meeting_id: meeting_id.to_string(),
            automatic,
            ok: result.is_ok(),
            error: result.as_ref().err().cloned(),
        },
    );
}

/// Called when a summary has been saved. Sends the meeting in the background when the user
/// turned on automatic sending; never delays or fails the summary itself.
pub fn notify_summary_completed<R: Runtime>(app: &AppHandle<R>, pool: &SqlitePool, meeting_id: &str) {
    let preferences = load_preferences(app);
    if !preferences.send_on_summary || preferences.url.trim().is_empty() {
        return;
    }
    let app = app.clone();
    let pool = pool.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let result = deliver_meeting(&pool, &preferences, &meeting_id, EVENT_SUMMARY_COMPLETED).await;
        report(&app, &meeting_id, true, &result);
    });
}

#[tauri::command]
pub async fn get_webhook_preferences<R: Runtime>(app: AppHandle<R>) -> Result<WebhookPreferences, String> {
    Ok(load_preferences(&app))
}

/// Saves the preferences and returns them as stored (URL trimmed). An empty URL turns the webhook off.
#[tauri::command]
pub async fn set_webhook_preferences<R: Runtime>(
    app: AppHandle<R>,
    preferences: WebhookPreferences,
) -> Result<WebhookPreferences, String> {
    let preferences = WebhookPreferences { url: preferences.url.trim().to_string(), ..preferences };
    if !preferences.url.is_empty() {
        parse_webhook_url(&preferences.url)?;
    }
    save_preferences(&app, &preferences)?;
    Ok(preferences)
}

/// Sends a made-up sample meeting to `url`, so a receiver can be set up before any real meeting
/// is sent. Returns the HTTP status.
#[tauri::command]
pub async fn send_webhook_test(url: String, include_transcript: bool) -> Result<u16, String> {
    let url = parse_webhook_url(&url)?;
    let payload = sample_payload(APP_VERSION, include_transcript, Utc::now());
    let result = post_payload(&url, &payload).await;
    match &result {
        Ok(status) => info!("Webhook test delivered (HTTP {})", status),
        Err(error) => warn!("Webhook test failed: {}", error),
    }
    result
}

/// Sends one meeting to the saved webhook URL now. Returns the HTTP status.
#[tauri::command]
pub async fn send_meeting_to_webhook<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
) -> Result<u16, String> {
    let preferences = load_preferences(&app);
    if preferences.url.trim().is_empty() {
        return Err("Add a webhook URL in Settings first".to_string());
    }
    let result = deliver_meeting(state.db_manager.pool(), &preferences, &meeting_id, EVENT_MEETING_SENT).await;
    report(&app, &meeting_id, false, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_default_to_off_with_everything_included() {
        let preferences = WebhookPreferences::default();
        assert!(preferences.url.is_empty());
        assert!(preferences.send_on_summary);
        assert!(preferences.include_transcript);
    }

    #[test]
    fn preferences_saved_by_an_older_build_fill_in_defaults() {
        let preferences: WebhookPreferences =
            serde_json::from_value(serde_json::json!({ "url": "https://hooks.example.com/x" })).unwrap();
        assert_eq!(preferences.url, "https://hooks.example.com/x");
        assert!(preferences.send_on_summary);
        assert!(preferences.include_transcript);

        let off: WebhookPreferences = serde_json::from_value(serde_json::json!({
            "url": "", "send_on_summary": false, "include_transcript": false
        }))
        .unwrap();
        assert!(!off.send_on_summary && !off.include_transcript);
    }

    #[test]
    fn stored_summary_markdown_is_exported() {
        let generated = serde_json::json!({ "markdown": "## Decisions\n\n- Ship it", "reasoning_stripped": false });
        let markdown = exportable_summary_markdown(&generated.to_string()).unwrap();
        assert!(markdown.contains("## Decisions") && markdown.contains("- Ship it"), "{markdown}");

        // An edited summary is saved with both the editor blocks and their markdown.
        let edited = serde_json::json!({
            "markdown": "## Decisions\n\n- Ship it on Friday",
            "summary_json": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Ship it on Friday" }] }]
        });
        assert!(exportable_summary_markdown(&edited.to_string()).unwrap().contains("Friday"));
    }

    #[test]
    fn summaries_without_markdown_are_not_exported() {
        let blocks_only = serde_json::json!({
            "summary_json": [{ "type": "paragraph", "content": [{ "type": "text", "text": "hello" }] }]
        });
        assert_eq!(exportable_summary_markdown(&blocks_only.to_string()), None);
        assert_eq!(exportable_summary_markdown(&serde_json::json!({ "markdown": "   " }).to_string()), None);
        assert_eq!(exportable_summary_markdown("not json"), None);
    }
}
