//! Talks to the Notion API: finds where pages should be created and creates them.
//!
//! Free of Tauri and database types so it can be tested against a local HTTP server.
//! Errors are written for the user and never contain the token.

use std::time::Duration;

use serde_json::Value;
use url::Url;

use super::page::{build_page_request, Parent, TranscriptMode};
use crate::webhook::payload::MeetingContent;

const NOTION_API: &str = "https://api.notion.com/";
/// The API version these requests are written for; Notion requires the header on every request.
const NOTION_VERSION: &str = "2026-12-01";
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(30);
/// Creating a page from a long transcript can take Notion a while.
const CREATE_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_NOTION_MESSAGE_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotionError {
    /// The token is wrong, revoked, or not a token at all.
    Unauthorized,
    /// The token is valid but the integration may not do this.
    Forbidden,
    /// The page or database does not exist, or is not shared with the integration.
    NotFound,
    /// Notion understood the request and refused its content; carries Notion's explanation.
    Validation(String),
    RateLimited,
    /// Notion failed (5xx).
    Server(u16),
    /// Any other HTTP status.
    Unexpected(u16),
    Timeout,
    Connect,
    Transport,
    /// A success response that does not look like what the API documents.
    BadResponse,
    /// The database has no data source to create pages in.
    NoDataSource,
}

impl std::fmt::Display for NotionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotionError::Unauthorized => write!(
                f,
                "Notion rejected the token. Copy the integration secret again from notion.so/profile/integrations."
            ),
            NotionError::Forbidden => write!(
                f,
                "The Notion integration is not allowed to do this. Give it the \"Read content\" and \"Insert content\" capabilities."
            ),
            NotionError::NotFound => write!(
                f,
                "Notion cannot see this page or database. Open it in Notion, then use the ••• menu → Connections to add your integration."
            ),
            NotionError::Validation(message) => write!(f, "Notion did not accept the page: {message}"),
            NotionError::RateLimited => write!(f, "Notion is limiting requests right now. Try again in a minute."),
            NotionError::Server(status) => write!(f, "Notion had a problem (HTTP {status}). Try again later."),
            NotionError::Unexpected(status) => write!(f, "Notion answered with HTTP {status}"),
            NotionError::Timeout => write!(
                f,
                "Notion did not answer in time. Check Notion before sending again: the page may have been created."
            ),
            NotionError::Connect => write!(f, "Could not connect to Notion. Check your internet connection."),
            NotionError::Transport => write!(f, "The request to Notion failed before an answer arrived"),
            NotionError::BadResponse => write!(f, "Notion sent an answer this version of Meetily does not understand"),
            NotionError::NoDataSource => write!(f, "This Notion database has no data source to add pages to"),
        }
    }
}

/// Where pages will be created, as found from the ID the user gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub parent: Parent,
    /// The database's or page's title in Notion; empty when it has none.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPage {
    pub id: String,
    /// A link people can open. Absent if Notion did not send one.
    pub url: Option<String>,
    /// The page was created without the transcript because Notion rejected it with the transcript.
    pub transcript_omitted: bool,
}

pub struct NotionClient {
    http: reqwest::Client,
    base: Url,
    token: String,
    create_timeout: Duration,
}

fn plain_text(rich_text: &Value) -> String {
    rich_text
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("plain_text").and_then(Value::as_str))
                .collect::<String>()
        })
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// A page's title is whichever of its properties has the `title` type.
fn page_title(page: &Value) -> String {
    page.get("properties")
        .and_then(Value::as_object)
        .and_then(|properties| {
            properties
                .values()
                .find(|property| property.get("type").and_then(Value::as_str) == Some("title"))
        })
        .map(|property| plain_text(&property["title"]))
        .unwrap_or_default()
}

impl NotionClient {
    pub fn new(token: &str) -> Result<Self, NotionError> {
        let base = Url::parse(NOTION_API).map_err(|_| NotionError::Transport)?;
        Self::with_base(token, base, CREATE_TIMEOUT)
    }

    fn with_base(token: &str, base: Url, create_timeout: Duration) -> Result<Self, NotionError> {
        let token = token.trim();
        // A token is sent in a header; anything that cannot be one cannot be a valid token.
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err(NotionError::Unauthorized);
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Meetily/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| NotionError::Transport)?;
        Ok(Self { http, base, token: token.to_string(), create_timeout })
    }

    async fn send(&self, request: reqwest::RequestBuilder, timeout: Duration) -> Result<Value, NotionError> {
        let response = request
            .bearer_auth(&self.token)
            .header("Notion-Version", NOTION_VERSION)
            .timeout(timeout)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    NotionError::Timeout
                } else if error.is_connect() {
                    NotionError::Connect
                } else {
                    NotionError::Transport
                }
            })?;

        let status = response.status();
        let body = response.json::<Value>().await;
        if status.is_success() {
            return body.map_err(|error| if error.is_timeout() { NotionError::Timeout } else { NotionError::BadResponse });
        }
        Err(match status.as_u16() {
            400 => {
                let message = body
                    .ok()
                    .and_then(|body| body.get("message").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "the request was not valid".to_string());
                NotionError::Validation(message.chars().take(MAX_NOTION_MESSAGE_CHARS).collect())
            }
            401 => NotionError::Unauthorized,
            403 => NotionError::Forbidden,
            404 => NotionError::NotFound,
            429 => NotionError::RateLimited,
            status if status >= 500 => NotionError::Server(status),
            status => NotionError::Unexpected(status),
        })
    }

    fn endpoint(&self, path: &str) -> Result<Url, NotionError> {
        self.base.join(path).map_err(|_| NotionError::Transport)
    }

    async fn get(&self, path: &str) -> Result<Value, NotionError> {
        self.send(self.http.get(self.endpoint(path)?), LOOKUP_TIMEOUT).await
    }

    /// Finds what `id` is. A database is tried first because that is what a meeting log usually
    /// is; then a data source, for people who copied that ID; then a page.
    pub async fn resolve_target(&self, id: &str) -> Result<Target, NotionError> {
        // "Not found" and "that ID is another kind of object" both mean: try the next kind.
        let is_other_kind = |error: &NotionError| matches!(error, NotionError::NotFound | NotionError::Validation(_));

        match self.get(&format!("v1/databases/{id}")).await {
            Ok(database) => {
                let data_source = database
                    .get("data_sources")
                    .and_then(Value::as_array)
                    .and_then(|sources| sources.first())
                    .and_then(|source| source.get("id"))
                    .and_then(Value::as_str)
                    .ok_or(NotionError::NoDataSource)?;
                return Ok(Target {
                    parent: Parent::DataSource(data_source.to_string()),
                    name: plain_text(&database["title"]),
                });
            }
            Err(error) if is_other_kind(&error) => {}
            Err(error) => return Err(error),
        }

        match self.get(&format!("v1/data_sources/{id}")).await {
            Ok(data_source) => {
                let found = data_source.get("id").and_then(Value::as_str).ok_or(NotionError::BadResponse)?;
                return Ok(Target {
                    parent: Parent::DataSource(found.to_string()),
                    name: plain_text(&data_source["title"]),
                });
            }
            Err(error) if is_other_kind(&error) => {}
            Err(error) => return Err(error),
        }

        match self.get(&format!("v1/pages/{id}")).await {
            Ok(page) => {
                let found = page.get("id").and_then(Value::as_str).ok_or(NotionError::BadResponse)?;
                Ok(Target { parent: Parent::Page(found.to_string()), name: page_title(&page) })
            }
            Err(error) if is_other_kind(&error) => Err(NotionError::NotFound),
            Err(error) => Err(error),
        }
    }

    async fn create_page(&self, body: &Value) -> Result<(String, Option<String>), NotionError> {
        let page = self
            .send(self.http.post(self.endpoint("v1/pages")?).json(body), self.create_timeout)
            .await?;
        let id = page.get("id").and_then(Value::as_str).ok_or(NotionError::BadResponse)?;
        let url = page
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("https://"))
            .map(str::to_string);
        Ok((id.to_string(), url))
    }

    /// Creates the meeting's page. If Notion refuses the page with the transcript on it, the page
    /// is created once more without the transcript, and says so, rather than not at all.
    pub async fn send_meeting(
        &self,
        parent: &Parent,
        content: &MeetingContent,
        recorded: &str,
        include_transcript: bool,
    ) -> Result<CreatedPage, NotionError> {
        let has_transcript = include_transcript && !content.rows.is_empty();
        let mode = if has_transcript { TranscriptMode::Include } else { TranscriptMode::Omit };

        match self.create_page(&build_page_request(parent, content, recorded, mode)).await {
            Ok((id, url)) => Ok(CreatedPage { id, url, transcript_omitted: false }),
            Err(NotionError::Validation(_)) if has_transcript => {
                let body = build_page_request(parent, content, recorded, TranscriptMode::OmitAfterRejection);
                let (id, url) = self.create_page(&body).await?;
                Ok(CreatedPage { id, url, transcript_omitted: true })
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webhook::payload::TranscriptRow;
    use chrono::{TimeZone, Utc};
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const TOKEN: &str = "ntn_test_token_never_logged";
    const ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    #[derive(Debug, Clone)]
    struct Seen {
        method: String,
        path: String,
        head: String,
        body: Value,
    }

    /// Answers one request per scripted response, in order, and records what it was asked.
    async fn notion(script: Vec<(u16, Value)>) -> (Url, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        tokio::spawn(async move {
            for (status, answer) in script {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 8192];
                let (head, body) = loop {
                    let read = socket.read(&mut buffer).await.unwrap();
                    assert!(read > 0, "connection closed mid-request");
                    request.extend_from_slice(&buffer[..read]);
                    let Some(head_end) = request.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&request[..head_end]).to_string();
                    let length = head
                        .lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if request.len() >= head_end + 4 + length {
                        break (head, request[head_end + 4..head_end + 4 + length].to_vec());
                    }
                };
                let mut first = head.lines().next().unwrap().split(' ');
                record.lock().unwrap().push(Seen {
                    method: first.next().unwrap().to_string(),
                    path: first.next().unwrap().to_string(),
                    head: head.to_ascii_lowercase(),
                    body: serde_json::from_slice(&body).unwrap_or(Value::Null),
                });
                let answer = answer.to_string();
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
                socket.shutdown().await.ok();
            }
        });
        (base, seen)
    }

    fn client(base: Url) -> NotionClient {
        NotionClient::with_base(TOKEN, base, Duration::from_secs(5)).unwrap()
    }

    fn error(status: u16, code: &str, message: &str) -> (u16, Value) {
        (status, json!({ "object": "error", "status": status, "code": code, "message": message }))
    }

    fn meeting(rows: usize) -> MeetingContent {
        MeetingContent {
            id: "meeting-1".to_string(),
            title: "Weekly sync".to_string(),
            created_at: Utc.with_ymd_and_hms(2026, 12, 10, 20, 0, 0).unwrap(),
            updated_at: Utc.with_ymd_and_hms(2026, 12, 10, 21, 0, 0).unwrap(),
            summary_markdown: Some("## Decisions\n\n- Ship it".to_string()),
            rows: (0..rows)
                .map(|i| TranscriptRow {
                    speaker: Some("Ana".to_string()),
                    text: format!("line {i}"),
                    timestamp: String::new(),
                    start_seconds: Some(i as f64),
                    end_seconds: None,
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn a_database_resolves_to_its_first_data_source_with_auth_and_version_headers() {
        let (base, seen) = notion(vec![(
            200,
            json!({
                "object": "database", "id": ID,
                "title": [{ "plain_text": "Meeting " }, { "plain_text": "notes" }],
                "data_sources": [{ "id": "ds-1", "name": "Meetings" }, { "id": "ds-2", "name": "Other" }]
            }),
        )])
        .await;

        let target = client(base).resolve_target(ID).await.unwrap();
        assert_eq!(target, Target { parent: Parent::DataSource("ds-1".into()), name: "Meeting notes".into() });

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", format!("/v1/databases/{ID}").as_str()));
        assert!(seen[0].head.contains(&format!("authorization: bearer {TOKEN}")), "{}", seen[0].head);
        assert!(seen[0].head.contains("notion-version: 2026-12-01"), "{}", seen[0].head);
    }

    #[tokio::test]
    async fn a_data_source_id_is_accepted_when_it_is_not_a_database() {
        let (base, seen) = notion(vec![
            error(404, "object_not_found", "Could not find database"),
            (200, json!({ "object": "data_source", "id": ID, "title": [{ "plain_text": "Meetings" }] })),
        ])
        .await;

        let target = client(base).resolve_target(ID).await.unwrap();
        assert_eq!(target, Target { parent: Parent::DataSource(ID.into()), name: "Meetings".into() });
        let paths: Vec<String> = seen.lock().unwrap().iter().map(|s| s.path.clone()).collect();
        assert_eq!(paths, [format!("/v1/databases/{ID}"), format!("/v1/data_sources/{ID}")]);
    }

    #[tokio::test]
    async fn a_page_is_accepted_last_and_named_by_its_title_property() {
        let (base, seen) = notion(vec![
            error(400, "validation_error", "Provided ID is a page, not a database"),
            error(404, "object_not_found", "Could not find data source"),
            (
                200,
                json!({
                    "object": "page", "id": ID,
                    "properties": {
                        "Tags": { "type": "multi_select", "multi_select": [] },
                        "Name": { "type": "title", "title": [{ "plain_text": "Reuniões" }] }
                    }
                }),
            ),
        ])
        .await;

        let target = client(base).resolve_target(ID).await.unwrap();
        assert_eq!(target, Target { parent: Parent::Page(ID.into()), name: "Reuniões".into() });
        assert_eq!(seen.lock().unwrap().last().unwrap().path, format!("/v1/pages/{ID}"));
    }

    #[tokio::test]
    async fn an_id_notion_cannot_see_explains_how_to_share_it() {
        let (base, seen) = notion(vec![
            error(404, "object_not_found", "x"),
            error(404, "object_not_found", "x"),
            error(404, "object_not_found", "x"),
        ])
        .await;

        let failure = client(base).resolve_target(ID).await.unwrap_err();
        assert_eq!(failure, NotionError::NotFound);
        assert!(failure.to_string().contains("Connections"), "{failure}");
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_bad_token_stops_at_the_first_request() {
        let (base, seen) = notion(vec![error(401, "unauthorized", "API token is invalid.")]).await;

        let failure = client(base).resolve_target(ID).await.unwrap_err();
        assert_eq!(failure, NotionError::Unauthorized);
        assert!(!failure.to_string().contains(TOKEN));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_database_without_data_sources_is_reported() {
        let (base, _) = notion(vec![(200, json!({ "object": "database", "id": ID, "title": [], "data_sources": [] }))]).await;
        assert_eq!(client(base).resolve_target(ID).await.unwrap_err(), NotionError::NoDataSource);
    }

    #[test]
    fn tokens_that_cannot_be_a_header_are_refused_before_any_request() {
        for token in ["", "   ", "two words", "line\nbreak", "çedilha"] {
            assert!(matches!(NotionClient::new(token), Err(NotionError::Unauthorized)), "{token:?}");
        }
        assert!(NotionClient::new("  ntn_abc123  ").is_ok());
    }

    #[tokio::test]
    async fn creates_the_page_with_the_built_request() {
        let (base, seen) = notion(vec![(
            200,
            json!({ "object": "page", "id": "page-1", "url": "https://app.notion.com/p/page-1" }),
        )])
        .await;
        let parent = Parent::DataSource("ds-1".into());
        let content = meeting(2);

        let page = client(base).send_meeting(&parent, &content, "2026-12-10 17:00", true).await.unwrap();
        assert_eq!(
            page,
            CreatedPage { id: "page-1".into(), url: Some("https://app.notion.com/p/page-1".into()), transcript_omitted: false }
        );

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("POST", "/v1/pages"));
        assert!(seen[0].head.contains("content-type: application/json"));
        assert!(seen[0].head.contains(&format!("authorization: bearer {TOKEN}")));
        assert!(seen[0].head.contains("notion-version: 2026-12-01"));
        assert_eq!(seen[0].body, build_page_request(&parent, &content, "2026-12-10 17:00", TranscriptMode::Include));
        assert!(seen[0].body["markdown"].as_str().unwrap().contains("<toggle heading=\"h2\">\nTranscript"));
    }

    #[tokio::test]
    async fn the_transcript_is_not_sent_when_the_user_left_it_out() {
        let (base, seen) = notion(vec![(200, json!({ "object": "page", "id": "page-1" }))]).await;

        let page = client(base).send_meeting(&Parent::Page(ID.into()), &meeting(3), "now", false).await.unwrap();
        assert_eq!(page, CreatedPage { id: "page-1".into(), url: None, transcript_omitted: false });
        let markdown = seen.lock().unwrap()[0].body["markdown"].as_str().unwrap().to_string();
        assert!(!markdown.contains("line 0") && !markdown.contains("toggle"), "{markdown}");
    }

    #[tokio::test]
    async fn a_page_notion_rejects_is_created_again_without_the_transcript() {
        let (base, seen) = notion(vec![
            error(400, "validation_error", "Markdown is too large to parse."),
            (200, json!({ "object": "page", "id": "page-2", "url": "https://app.notion.com/p/page-2" })),
        ])
        .await;

        let page = client(base).send_meeting(&Parent::DataSource("ds-1".into()), &meeting(4), "now", true).await.unwrap();
        assert_eq!(page.id, "page-2");
        assert!(page.transcript_omitted);

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let first = seen[0].body["markdown"].as_str().unwrap();
        let second = seen[1].body["markdown"].as_str().unwrap();
        assert!(first.contains("line 3"));
        assert!(!second.contains("line 0") && !second.contains("toggle"), "{second}");
        assert!(second.contains("## Decisions") && second.contains("Notion did not accept it"), "{second}");
        assert_eq!(seen[1].body["properties"], seen[0].body["properties"]);
    }

    #[tokio::test]
    async fn a_rejection_without_a_transcript_is_reported_with_notions_reason_and_not_retried() {
        let (base, seen) = notion(vec![error(400, "validation_error", "Title is not a property that exists.")]).await;

        let failure = client(base).send_meeting(&Parent::Page(ID.into()), &meeting(0), "now", true).await.unwrap_err();
        assert_eq!(failure, NotionError::Validation("Title is not a property that exists.".into()));
        assert_eq!(failure.to_string(), "Notion did not accept the page: Title is not a property that exists.");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn other_failures_are_not_retried_and_read_clearly() {
        for (status, code, expected) in [
            (404, "object_not_found", NotionError::NotFound),
            (403, "restricted_resource", NotionError::Forbidden),
            (429, "rate_limited", NotionError::RateLimited),
            (503, "service_unavailable", NotionError::Server(503)),
            (409, "conflict_error", NotionError::Unexpected(409)),
        ] {
            let (base, seen) = notion(vec![error(status, code, "x")]).await;
            let failure = client(base).send_meeting(&Parent::DataSource("ds-1".into()), &meeting(2), "now", true).await.unwrap_err();
            assert_eq!(failure, expected);
            assert!(!failure.to_string().contains(TOKEN) && !failure.to_string().is_empty());
            assert_eq!(seen.lock().unwrap().len(), 1, "{status} was retried");
        }
    }

    #[tokio::test]
    async fn a_page_without_an_id_or_with_an_unsafe_link_is_handled() {
        let (base, _) = notion(vec![(200, json!({ "object": "page" }))]).await;
        let failure = client(base).send_meeting(&Parent::Page(ID.into()), &meeting(0), "now", false).await.unwrap_err();
        assert_eq!(failure, NotionError::BadResponse);

        let (base, _) = notion(vec![(200, json!({ "object": "page", "id": "page-1", "url": "javascript:alert(1)" }))]).await;
        let page = client(base).send_meeting(&Parent::Page(ID.into()), &meeting(0), "now", false).await.unwrap();
        assert_eq!(page.url, None);
    }

    #[tokio::test]
    async fn a_notion_that_never_answers_times_out_with_a_duplicate_warning() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let client = NotionClient::with_base(TOKEN, base, Duration::from_secs(1)).unwrap();
        let failure = client.send_meeting(&Parent::Page(ID.into()), &meeting(1), "now", true).await.unwrap_err();
        assert_eq!(failure, NotionError::Timeout);
        assert!(failure.to_string().contains("may have been created"));
        server.abort();
    }

    #[tokio::test]
    async fn a_refused_connection_is_a_readable_error() {
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
        let base = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let failure = client(base).resolve_target(ID).await.unwrap_err();
        assert_eq!(failure, NotionError::Connect);
    }
}
