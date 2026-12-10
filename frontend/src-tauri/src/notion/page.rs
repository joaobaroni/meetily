//! Turns a meeting into the body of Notion's "create a page" request, and reads Notion IDs out
//! of what the user pastes.
//!
//! Kept free of Tauri, database and HTTP types so the request can be tested on its own.
//!
//! The page content is sent as Notion-flavored Markdown (`markdown_version: "v2"`): the summary
//! goes in as written, and the transcript goes in a collapsed toggle so the page stays short.

use serde_json::{json, Value};

use crate::webhook::payload::{MeetingContent, TranscriptRow};

/// Notion rejects rich text longer than this, and a page title is rich text.
const MAX_TITLE_CHARS: usize = 2000;
/// Transcript rows are grouped into paragraphs so that a long meeting stays far below Notion's
/// limit of 5,000 blocks per request.
const ROWS_PER_PARAGRAPH: usize = 8;
const MAX_PARAGRAPH_CHARS: usize = 1500;

/// Where new pages are created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parent {
    /// A database's data source: each meeting becomes a row.
    DataSource(String),
    /// A page: each meeting becomes a sub-page.
    Page(String),
}

impl Parent {
    fn to_json(&self) -> Value {
        match self {
            Parent::DataSource(id) => json!({ "data_source_id": id }),
            Parent::Page(id) => json!({ "page_id": id }),
        }
    }
}

/// Reads the 32-digit ID out of a Notion link (`https://www.notion.so/team/Meetings-<id>?v=...`,
/// `https://app.notion.com/p/<id>`) or a bare ID, and returns it in dashed UUID form.
pub fn parse_notion_id(input: &str) -> Result<String, String> {
    const HELP: &str = "Paste the link to a Notion database or page (in Notion: Share, then Copy link)";
    let trimmed = input.trim();
    // Only the path names the page; the `?v=` query of a database link is the ID of a view.
    let without_query = trimmed.split(['?', '#']).next().unwrap_or_default();
    let last_segment = without_query.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let compact: String = last_segment.chars().filter(|c| *c != '-').collect();
    if compact.len() < 32 || !compact.is_char_boundary(compact.len() - 32) {
        return Err(HELP.to_string());
    }
    let id = &compact[compact.len() - 32..];
    if !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(HELP.to_string());
    }
    let id = id.to_ascii_lowercase();
    Ok(format!("{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]))
}

/// Makes `text` literal in Notion-flavored Markdown: characters that would start inline
/// formatting, links, tags, math or entities are backslash-escaped, and line breaks become spaces.
pub fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        match character {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '$' | '~' | '|' | '&' => {
                escaped.push('\\');
                escaped.push(character);
            }
            '\r' | '\n' => escaped.push(' '),
            _ => escaped.push(character),
        }
    }
    escaped
}

/// Escapes a whole line: on top of [`escape_text`], a line that would begin a heading, list,
/// divider or heading underline is kept as plain text. (A quote's `>` is already escaped.)
fn escape_line(line: &str) -> String {
    let escaped = escape_text(line.trim());
    let starts_block = match escaped.chars().next() {
        Some('#' | '-' | '+' | '=') => true,
        Some(first) if first.is_ascii_digit() => {
            let rest = escaped.trim_start_matches(|c: char| c.is_ascii_digit());
            rest.starts_with('.') || rest.starts_with(')')
        }
        _ => false,
    };
    if starts_block {
        if let Some(digits_end) = escaped.find(|c: char| !c.is_ascii_digit()).filter(|end| *end > 0) {
            // `12. words` would be a numbered list; escape the dot, not the digits.
            return format!("{}\\{}", &escaped[..digits_end], &escaped[digits_end..]);
        }
        return format!("\\{escaped}");
    }
    escaped
}

/// The transcript as paragraphs of a few rows each, rows separated by hard line breaks.
fn transcript_paragraphs(rows: &[TranscriptRow]) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut chars = 0usize;
    for row in rows {
        let line = escape_line(&row.line());
        if line.is_empty() {
            continue;
        }
        let line_chars = line.chars().count();
        if !lines.is_empty() && (lines.len() >= ROWS_PER_PARAGRAPH || chars + line_chars > MAX_PARAGRAPH_CHARS) {
            // A trailing backslash is a hard line break in Notion-flavored Markdown.
            paragraphs.push(lines.join("\\\n"));
            lines.clear();
            chars = 0;
        }
        chars += line_chars;
        lines.push(line);
    }
    if !lines.is_empty() {
        paragraphs.push(lines.join("\\\n"));
    }
    paragraphs
}

/// What went into a page besides the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptMode {
    /// Put the transcript in a collapsed "Transcript" toggle.
    Include,
    /// The user chose not to send transcripts.
    Omit,
    /// Notion rejected the page with the transcript; say so on the page instead.
    OmitAfterRejection,
}

/// The page content as Notion-flavored Markdown. `recorded` is the meeting's start in local
/// time, already formatted for people.
pub fn page_markdown(content: &MeetingContent, recorded: &str, transcript: TranscriptMode) -> String {
    let mut blocks: Vec<String> = Vec::new();

    let mut facts = format!("Recorded {}", escape_text(recorded));
    let speakers = content.speakers();
    if !speakers.is_empty() {
        let names: Vec<String> = speakers.iter().map(|name| escape_text(name)).collect();
        facts.push_str(&format!(" · Speakers: {}", names.join(", ")));
    }
    blocks.push(facts);

    match content.summary_markdown.as_deref().map(str::trim).filter(|summary| !summary.is_empty()) {
        Some(summary) => blocks.push(summary.to_string()),
        None => blocks.push("No summary has been generated for this meeting yet.".to_string()),
    }

    match transcript {
        TranscriptMode::Include => {
            let paragraphs = transcript_paragraphs(&content.rows);
            if !paragraphs.is_empty() {
                // Title on the line after the tag, children after one blank line, no padding
                // before the closing tag.
                blocks.push(format!(
                    "<toggle heading=\"h2\">\nTranscript\n\n{}\n</toggle>",
                    paragraphs.join("\n\n")
                ));
            }
        }
        TranscriptMode::Omit => {}
        TranscriptMode::OmitAfterRejection => blocks.push(
            "The transcript is not on this page: Notion did not accept it. It is still in Meetily.".to_string(),
        ),
    }

    blocks.join("\n\n")
}

fn page_title(title: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = if title.is_empty() { "Untitled meeting".to_string() } else { title };
    title.chars().take(MAX_TITLE_CHARS).collect()
}

/// The JSON body for `POST /v1/pages`.
pub fn build_page_request(
    parent: &Parent,
    content: &MeetingContent,
    recorded: &str,
    transcript: TranscriptMode,
) -> Value {
    json!({
        "parent": parent.to_json(),
        // `title` is the ID of the title property in every data source, whatever its name,
        // and the only property a page under a page has.
        "properties": {
            "title": { "title": [{ "text": { "content": page_title(&content.title) } }] }
        },
        "markdown_version": "v2",
        "markdown": page_markdown(content, recorded, transcript),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn row(speaker: Option<&str>, start: f64, text: &str) -> TranscriptRow {
        TranscriptRow {
            speaker: speaker.map(str::to_string),
            text: text.to_string(),
            timestamp: "14:03:22".to_string(),
            start_seconds: Some(start),
            end_seconds: Some(start + 2.0),
        }
    }

    fn content(rows: Vec<TranscriptRow>) -> MeetingContent {
        MeetingContent {
            id: "meeting-1".to_string(),
            title: "Weekly sync".to_string(),
            created_at: Utc.with_ymd_and_hms(2026, 12, 10, 20, 0, 0).unwrap(),
            updated_at: Utc.with_ymd_and_hms(2026, 12, 10, 21, 0, 0).unwrap(),
            summary_markdown: Some("## Decisions\n\n- **Ship** it on Friday".to_string()),
            rows,
        }
    }

    const ID: &str = "0123456789abcdef0123456789abcdef";
    const DASHED: &str = "01234567-89ab-cdef-0123-456789abcdef";

    #[test]
    fn ids_are_read_from_links_and_bare_ids() {
        for input in [
            format!("https://www.notion.so/acme/Meetings-{ID}?v=ffffffffffffffffffffffffffffffff&pvs=4"),
            format!("https://www.notion.so/{ID}"),
            format!("https://app.notion.com/p/{ID}"),
            format!("https://app.notion.com/p/Reuni-es-de-equipe-{ID}/"),
            format!("https://www.notion.so/acme/{DASHED}#block"),
            format!("  {ID}  "),
            DASHED.to_string(),
            ID.to_ascii_uppercase(),
        ] {
            assert_eq!(parse_notion_id(&input).as_deref(), Ok(DASHED), "{input}");
        }
    }

    #[test]
    fn the_view_id_in_a_database_link_is_not_mistaken_for_the_database() {
        let link = "https://www.notion.so/acme/Meetings?v=ffffffffffffffffffffffffffffffff";
        assert!(parse_notion_id(link).is_err());
    }

    #[test]
    fn text_without_an_id_is_rejected_with_guidance() {
        for input in ["", "   ", "Meetings", "https://www.notion.so/acme/Meetings", "0123456789abcdef", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz", "éééééééééééééééééééééééééééééééé"] {
            let error = parse_notion_id(input).unwrap_err();
            assert!(error.contains("Copy link"), "{input:?}: {error}");
        }
    }

    #[test]
    fn request_targets_a_data_source_or_a_page() {
        let meeting = content(vec![]);
        let in_database = build_page_request(&Parent::DataSource(DASHED.into()), &meeting, "2026-12-10 17:00", TranscriptMode::Include);
        assert_eq!(in_database["parent"], json!({ "data_source_id": DASHED }));
        let under_page = build_page_request(&Parent::Page(DASHED.into()), &meeting, "2026-12-10 17:00", TranscriptMode::Include);
        assert_eq!(under_page["parent"], json!({ "page_id": DASHED }));

        for request in [in_database, under_page] {
            assert_eq!(request["properties"], json!({ "title": { "title": [{ "text": { "content": "Weekly sync" } }] } }));
            assert_eq!(request["markdown_version"], "v2");
            let mut keys: Vec<&String> = request.as_object().unwrap().keys().collect();
            keys.sort();
            assert_eq!(keys, ["markdown", "markdown_version", "parent", "properties"]);
        }
    }

    #[test]
    fn title_is_cleaned_capped_and_never_empty() {
        let mut meeting = content(vec![]);
        meeting.title = "  Line one\nline two  ".to_string();
        let request = build_page_request(&Parent::Page(DASHED.into()), &meeting, "now", TranscriptMode::Omit);
        assert_eq!(request["properties"]["title"]["title"][0]["text"]["content"], "Line one line two");

        meeting.title = "é".repeat(2500);
        let request = build_page_request(&Parent::Page(DASHED.into()), &meeting, "now", TranscriptMode::Omit);
        let title = request["properties"]["title"]["title"][0]["text"]["content"].as_str().unwrap();
        assert_eq!(title.chars().count(), 2000);

        meeting.title = "   ".to_string();
        let request = build_page_request(&Parent::Page(DASHED.into()), &meeting, "now", TranscriptMode::Omit);
        assert_eq!(request["properties"]["title"]["title"][0]["text"]["content"], "Untitled meeting");
    }

    #[test]
    fn page_has_facts_then_the_summary_as_written_then_the_transcript_toggle() {
        let meeting = content(vec![row(Some("Ana"), 0.0, "Bom dia."), row(Some("Noah"), 65.0, "Morning.")]);
        let markdown = page_markdown(&meeting, "2026-12-10 17:00", TranscriptMode::Include);
        assert_eq!(
            markdown,
            "Recorded 2026-12-10 17:00 · Speakers: Ana, Noah\n\n\
             ## Decisions\n\n- **Ship** it on Friday\n\n\
             <toggle heading=\"h2\">\nTranscript\n\n\\[00:00\\] Ana: Bom dia.\\\n\\[01:05\\] Noah: Morning.\n</toggle>"
        );
    }

    #[test]
    fn transcript_can_be_left_out_and_a_rejection_is_explained_on_the_page() {
        let meeting = content(vec![row(Some("Ana"), 0.0, "Private words.")]);

        let omitted = page_markdown(&meeting, "now", TranscriptMode::Omit);
        assert!(!omitted.contains("Private words") && !omitted.contains("toggle"), "{omitted}");
        assert!(omitted.ends_with("- **Ship** it on Friday"), "{omitted}");

        let rejected = page_markdown(&meeting, "now", TranscriptMode::OmitAfterRejection);
        assert!(!rejected.contains("Private words") && !rejected.contains("toggle"), "{rejected}");
        assert!(rejected.ends_with("Notion did not accept it. It is still in Meetily."), "{rejected}");
    }

    #[test]
    fn a_meeting_without_summary_or_rows_still_makes_a_page() {
        let mut meeting = content(vec![]);
        meeting.summary_markdown = None;
        let markdown = page_markdown(&meeting, "2026-12-10 17:00", TranscriptMode::Include);
        assert_eq!(markdown, "Recorded 2026-12-10 17:00\n\nNo summary has been generated for this meeting yet.");
    }

    #[test]
    fn spoken_text_cannot_become_formatting_tags_or_math() {
        let meeting = content(vec![
            row(Some("A_n*a"), 1.0, "Costs $5 to $10, see <b>docs</b> & [this](http://x) `now` ~ok~ a|b c\\d"),
            row(None, 2.0, "line one\nline two"),
        ]);
        let markdown = page_markdown(&meeting, "now", TranscriptMode::Include);
        assert!(markdown.contains("Speakers: A\\_n\\*a\n"), "{markdown}");
        assert!(markdown.contains(
            "\\[00:01\\] A\\_n\\*a: Costs \\$5 to \\$10, see \\<b\\>docs\\</b\\> \\& \\[this\\](http://x) \\`now\\` \\~ok\\~ a\\|b c\\\\d"
        ), "{markdown}");
        assert!(markdown.contains("\\[00:02\\] line one line two"), "{markdown}");
    }

    #[test]
    fn lines_that_would_start_a_block_stay_text() {
        for (text, expected) in [
            ("# not a heading", "\\# not a heading"),
            ("- not a bullet", "\\- not a bullet"),
            ("+ not a bullet", "\\+ not a bullet"),
            ("> not a quote", "\\> not a quote"),
            ("12. not a list", "12\\. not a list"),
            ("3) not a list", "3\\) not a list"),
            ("2026 was fine", "2026 was fine"),
            ("=== not a rule", "\\=== not a rule"),
            ("plain", "plain"),
        ] {
            assert_eq!(escape_line(text), expected, "{text:?}");
        }
    }

    #[test]
    fn long_transcripts_are_grouped_into_few_blocks() {
        let rows: Vec<TranscriptRow> = (0..100).map(|i| row(Some("Ana"), i as f64, "word ")).collect();
        let paragraphs = transcript_paragraphs(&rows);
        assert_eq!(paragraphs.len(), 13); // 100 rows, 8 per paragraph
        assert_eq!(paragraphs[0].matches("\\\n").count(), 7);
        assert!(paragraphs.iter().all(|p| !p.contains("\n\n") && !p.ends_with('\\')));

        // Very long rows get a paragraph each instead of one enormous paragraph.
        let long: Vec<TranscriptRow> = (0..3).map(|i| row(None, i as f64, &"x".repeat(1200))).collect();
        assert_eq!(transcript_paragraphs(&long).len(), 3);
    }
}
