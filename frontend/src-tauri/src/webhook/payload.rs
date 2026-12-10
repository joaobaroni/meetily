//! What the webhook sends, and which URLs it may be sent to.
//!
//! Kept free of Tauri and database types so the shape of the request can be tested on its own.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use url::{Host, Url};

/// A summary finished generating and the webhook is set to send automatically.
pub const EVENT_SUMMARY_COMPLETED: &str = "summary.completed";
/// The user pressed "Send to webhook" on a meeting.
pub const EVENT_MEETING_SENT: &str = "meeting.sent";
/// The user pressed "Send test" in Settings; the content is a made-up sample.
pub const EVENT_TEST: &str = "webhook.test";

/// The body of every webhook request. All keys are always present (absent values are `null`)
/// so that a receiver can map fields from any one delivery, including the test.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WebhookPayload {
    pub event: String,
    /// When this request was built, RFC 3339 in UTC.
    pub sent_at: String,
    pub app: AppInfo,
    pub meeting: MeetingInfo,
    /// The summary as markdown, without its title line. `null` when the meeting has no summary yet.
    pub summary_markdown: Option<String>,
    /// Names of the speakers in the transcript, in order of first appearance. Empty when speakers
    /// have not been identified.
    pub speakers: Vec<String>,
    /// The whole transcript as text, one line per row: `[MM:SS] Speaker: words`.
    /// `null` when the user chose not to send transcripts.
    pub transcript_text: Option<String>,
    /// The same transcript row by row. `null` when the user chose not to send transcripts.
    pub transcript: Option<Vec<TranscriptEntry>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeetingInfo {
    pub id: String,
    pub title: String,
    /// RFC 3339 in UTC.
    pub created_at: String,
    /// RFC 3339 in UTC.
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranscriptEntry {
    /// `[MM:SS]` from the start of the recording, or the stored wall-clock time for old rows.
    pub time: String,
    pub speaker: Option<String>,
    pub text: String,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
}

/// One transcript row as the payload needs it; `speaker` is the name shown to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRow {
    pub speaker: Option<String>,
    pub text: String,
    /// Wall-clock time stored with the row, used only when `start_seconds` is unknown.
    pub timestamp: String,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
}

/// Everything about one meeting that a payload is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingContent {
    pub id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub summary_markdown: Option<String>,
    /// Rows in transcript order.
    pub rows: Vec<TranscriptRow>,
}

fn rfc3339(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

impl TranscriptRow {
    /// Recording-relative `[MM:SS]`, the format the app uses when it copies a transcript;
    /// the stored wall-clock time for old rows that have no recording-relative time.
    pub fn time_label(&self) -> String {
        match self.start_seconds {
            Some(seconds) if seconds.is_finite() && seconds >= 0.0 => {
                let total = seconds.floor() as u64;
                format!("[{:02}:{:02}]", total / 60, total % 60)
            }
            _ => self.timestamp.clone(),
        }
    }

    /// The row as one line of text: `[MM:SS] Speaker: words`.
    pub fn line(&self) -> String {
        match self.speaker.as_deref() {
            Some(speaker) => format!("{} {}: {}", self.time_label(), speaker, self.text),
            None => format!("{} {}", self.time_label(), self.text),
        }
    }
}

impl MeetingContent {
    /// Names of the speakers, in order of first appearance.
    pub fn speakers(&self) -> Vec<String> {
        let mut speakers: Vec<String> = Vec::new();
        for speaker in self.rows.iter().filter_map(|row| row.speaker.as_ref()) {
            if !speakers.contains(speaker) {
                speakers.push(speaker.clone());
            }
        }
        speakers
    }
}

pub fn build_payload(
    event: &str,
    app_version: &str,
    content: MeetingContent,
    include_transcript: bool,
    now: DateTime<Utc>,
) -> WebhookPayload {
    let speakers = content.speakers();

    let (transcript_text, transcript) = if include_transcript {
        let text = content.rows.iter().map(TranscriptRow::line).collect::<Vec<_>>().join("\n");
        let entries = content
            .rows
            .iter()
            .map(|row| TranscriptEntry {
                time: row.time_label(),
                speaker: row.speaker.clone(),
                text: row.text.clone(),
                start_seconds: row.start_seconds,
                end_seconds: row.end_seconds,
            })
            .collect();
        (Some(text), Some(entries))
    } else {
        (None, None)
    };

    WebhookPayload {
        event: event.to_string(),
        sent_at: rfc3339(now),
        app: AppInfo { name: "meetily".to_string(), version: app_version.to_string() },
        meeting: MeetingInfo {
            id: content.id,
            title: content.title,
            created_at: rfc3339(content.created_at),
            updated_at: rfc3339(content.updated_at),
        },
        summary_markdown: content.summary_markdown,
        speakers,
        transcript_text,
        transcript,
    }
}

/// A made-up meeting with the same shape as a real delivery, for the "Send test" button.
pub fn sample_payload(app_version: &str, include_transcript: bool, now: DateTime<Utc>) -> WebhookPayload {
    let row = |speaker: &str, start: f64, end: f64, text: &str| TranscriptRow {
        speaker: Some(speaker.to_string()),
        text: text.to_string(),
        timestamp: String::new(),
        start_seconds: Some(start),
        end_seconds: Some(end),
    };
    let content = MeetingContent {
        id: "meeting-test-sample".to_string(),
        title: "Sample meeting (webhook test)".to_string(),
        created_at: now,
        updated_at: now,
        summary_markdown: Some(
            "## Summary\n\nThis is a test delivery from Meetily. No real meeting content is included.\n\n\
             ## Action items\n\n- Map these fields in your automation\n- Record a meeting to receive a real one"
                .to_string(),
        ),
        rows: vec![
            row("Speaker 1", 0.0, 4.0, "This is a sample transcript line."),
            row("Speaker 2", 4.0, 9.5, "And this is a second speaker answering."),
        ],
    };
    build_payload(EVENT_TEST, app_version, content, include_transcript, now)
}

fn is_this_computer(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Meeting content leaves the machine through this URL, so it must be `https://`.
/// Plain `http://` is accepted only for a receiver on this computer.
pub fn parse_webhook_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim())
        .map_err(|_| "Enter a full URL, such as https://example.com/hook".to_string())?;
    if url.host_str().is_none_or(str::is_empty) {
        return Err("Enter a full URL, such as https://example.com/hook".to_string());
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_this_computer(&url) => Ok(url),
        "http" => Err(
            "Use an https:// URL. Plain http:// is only accepted for a receiver on this computer (localhost)."
                .to_string(),
        ),
        _ => Err("The webhook URL must start with https://".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, hour, 0, 0).unwrap()
    }

    fn row(speaker: Option<&str>, start: Option<f64>, text: &str) -> TranscriptRow {
        TranscriptRow {
            speaker: speaker.map(str::to_string),
            text: text.to_string(),
            timestamp: "14:03:22".to_string(),
            start_seconds: start,
            end_seconds: start.map(|s| s + 2.0),
        }
    }

    fn content(rows: Vec<TranscriptRow>) -> MeetingContent {
        MeetingContent {
            id: "meeting-1".to_string(),
            title: "Weekly sync".to_string(),
            created_at: at(14),
            updated_at: at(15),
            summary_markdown: Some("## Decisions\n\n- Ship it".to_string()),
            rows,
        }
    }

    #[test]
    fn payload_carries_meeting_summary_and_labelled_transcript() {
        let rows = vec![
            row(Some("Ana"), Some(0.4), "Bom dia."),
            row(Some("Noah"), Some(65.9), "Morning."),
            row(Some("Ana"), Some(3725.0), "Vamos começar."),
        ];
        let payload = build_payload(EVENT_SUMMARY_COMPLETED, "0.5.0", content(rows), true, at(16));

        assert_eq!(payload.event, "summary.completed");
        assert_eq!(payload.sent_at, "2026-12-10T16:00:00Z");
        assert_eq!(payload.app, AppInfo { name: "meetily".into(), version: "0.5.0".into() });
        assert_eq!(payload.meeting.id, "meeting-1");
        assert_eq!(payload.meeting.title, "Weekly sync");
        assert_eq!(payload.meeting.created_at, "2026-12-10T14:00:00Z");
        assert_eq!(payload.meeting.updated_at, "2026-12-10T15:00:00Z");
        assert_eq!(payload.summary_markdown.as_deref(), Some("## Decisions\n\n- Ship it"));
        assert_eq!(payload.speakers, ["Ana", "Noah"]);
        assert_eq!(
            payload.transcript_text.as_deref(),
            Some("[00:00] Ana: Bom dia.\n[01:05] Noah: Morning.\n[62:05] Ana: Vamos começar.")
        );
        let entries = payload.transcript.unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[1].time, "[01:05]");
        assert_eq!(entries[1].speaker.as_deref(), Some("Noah"));
        assert_eq!(entries[1].text, "Morning.");
        assert_eq!(entries[1].start_seconds, Some(65.9));
        assert_eq!(entries[1].end_seconds, Some(67.9));
    }

    #[test]
    fn unlabelled_and_untimed_rows_fall_back_to_plain_lines() {
        let rows = vec![row(None, Some(12.0), "No speaker yet."), row(None, None, "Old row.")];
        let payload = build_payload(EVENT_MEETING_SENT, "0.5.0", content(rows), true, at(16));

        assert!(payload.speakers.is_empty());
        assert_eq!(
            payload.transcript_text.as_deref(),
            Some("[00:12] No speaker yet.\n14:03:22 Old row.")
        );
    }

    #[test]
    fn transcript_is_left_out_when_not_included_but_keys_stay() {
        let rows = vec![row(Some("Ana"), Some(1.0), "Private words.")];
        let payload = build_payload(EVENT_MEETING_SENT, "0.5.0", content(rows), false, at(16));
        let json = serde_json::to_value(&payload).unwrap();

        assert!(json["transcript_text"].is_null());
        assert!(json["transcript"].is_null());
        assert!(!json.to_string().contains("Private words."));
        // Speaker names are still listed, and the summary is still sent.
        assert_eq!(json["speakers"], serde_json::json!(["Ana"]));
        assert_eq!(json["summary_markdown"], "## Decisions\n\n- Ship it");
        let object = json.as_object().unwrap();
        for key in ["event", "sent_at", "app", "meeting", "summary_markdown", "speakers", "transcript_text", "transcript"] {
            assert!(object.contains_key(key), "missing {key}");
        }
        assert_eq!(object.len(), 8);
    }

    #[test]
    fn missing_summary_is_null() {
        let mut meeting = content(vec![row(None, Some(0.0), "Hi.")]);
        meeting.summary_markdown = None;
        let json = serde_json::to_value(build_payload(EVENT_MEETING_SENT, "0.5.0", meeting, true, at(16))).unwrap();
        assert!(json["summary_markdown"].is_null());
        assert_eq!(json["transcript"][0]["text"], "Hi.");
    }

    #[test]
    fn sample_payload_has_the_real_shape_and_says_it_is_a_test() {
        let with = serde_json::to_value(sample_payload("0.5.0", true, at(16))).unwrap();
        assert_eq!(with["event"], "webhook.test");
        assert!(with["summary_markdown"].as_str().unwrap().contains("test delivery"));
        assert_eq!(with["speakers"], serde_json::json!(["Speaker 1", "Speaker 2"]));
        assert_eq!(with["transcript"].as_array().unwrap().len(), 2);

        let without = serde_json::to_value(sample_payload("0.5.0", false, at(16))).unwrap();
        assert!(without["transcript"].is_null());
        assert_eq!(
            with.as_object().unwrap().keys().collect::<Vec<_>>(),
            without.as_object().unwrap().keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn https_urls_are_accepted_and_trimmed() {
        let url = parse_webhook_url("  https://hooks.example.com/catch/123/abc?x=1  ").unwrap();
        assert_eq!(url.as_str(), "https://hooks.example.com/catch/123/abc?x=1");
    }

    #[test]
    fn plain_http_is_only_accepted_for_this_computer() {
        for raw in ["http://localhost:5678/webhook/x", "http://LOCALHOST/hook", "http://127.0.0.1:5678/hook", "http://[::1]:5678/hook"] {
            assert!(parse_webhook_url(raw).is_ok(), "rejected {raw:?}");
        }
        for raw in ["http://example.com/hook", "http://192.168.0.10/hook", "http://localhost.example.com/hook"] {
            let error = parse_webhook_url(raw).unwrap_err();
            assert!(error.contains("https://"), "{raw:?}: {error}");
        }
    }

    #[test]
    fn other_schemes_and_malformed_urls_are_rejected() {
        for raw in ["", "   ", "hooks.example.com/x", "/relative", "ftp://example.com/x", "file:///etc/passwd", "javascript:alert(1)", "https://"] {
            assert!(parse_webhook_url(raw).is_err(), "accepted {raw:?}");
        }
    }
}
