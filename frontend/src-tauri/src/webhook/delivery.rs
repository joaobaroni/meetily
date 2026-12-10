//! Sends one payload to the webhook URL. One attempt, no retries: a receiver that got the
//! request but answered late would otherwise be sent the same meeting twice.

use std::time::Duration;

use url::Url;

use super::payload::WebhookPayload;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// POSTs `payload` as JSON and returns the HTTP status when it is a success (2xx).
///
/// Errors are written for the user and never contain the URL, which is a secret for most
/// webhook receivers.
pub async fn post_payload(url: &Url, payload: &WebhookPayload) -> Result<u16, String> {
    post_payload_with_timeout(url, payload, REQUEST_TIMEOUT).await
}

async fn post_payload_with_timeout(url: &Url, payload: &WebhookPayload, timeout: Duration) -> Result<u16, String> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        // A redirected POST is re-sent as a GET without its body; report the redirect instead.
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Meetily-Webhook/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "Could not prepare the webhook request".to_string())?;

    let response = client
        .post(url.clone())
        .header("X-Meetily-Event", payload.event.as_str())
        .json(payload)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                format!("The webhook did not answer within {} seconds", timeout.as_secs())
            } else if error.is_connect() {
                "Could not connect to the webhook URL".to_string()
            } else {
                "The webhook request failed before an answer arrived".to_string()
            }
        })?;

    let status = response.status();
    if status.is_success() {
        Ok(status.as_u16())
    } else if status.is_redirection() {
        Err(format!(
            "The webhook answered with a redirect (HTTP {}); use the final URL instead",
            status.as_u16()
        ))
    } else {
        Err(format!("The webhook answered with HTTP {}", status.as_u16()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webhook::payload::{sample_payload, EVENT_TEST};
    use chrono::Utc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Accepts one HTTP request, answers with `status_line`, and returns the raw request.
    async fn serve_once(status_line: &'static str) -> (Url, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://127.0.0.1:{}/hook?token=secret", listener.local_addr().unwrap().port())).unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = socket.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some(header_end) = text.find("\r\n\r\n") {
                    let length = text[..header_end]
                        .lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if request.len() >= header_end + 4 + length {
                        break;
                    }
                }
            }
            let response = format!("{status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
            String::from_utf8(request).unwrap()
        });
        (url, handle)
    }

    #[tokio::test]
    async fn posts_the_payload_as_json_to_the_exact_url() {
        let (url, server) = serve_once("HTTP/1.1 200 OK").await;
        let payload = sample_payload("0.5.0", true, Utc::now());

        assert_eq!(post_payload(&url, &payload).await, Ok(200));

        let request = server.await.unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let head_lower = head.to_ascii_lowercase();
        assert!(head.starts_with("POST /hook?token=secret HTTP/1.1"), "{head}");
        assert!(head_lower.contains("content-type: application/json"), "{head}");
        assert!(head_lower.contains(&format!("x-meetily-event: {EVENT_TEST}")), "{head}");
        assert!(head_lower.contains("user-agent: meetily-webhook/"), "{head}");
        let sent: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(sent, serde_json::to_value(&payload).unwrap());
    }

    #[tokio::test]
    async fn other_success_statuses_count_as_delivered() {
        let (url, server) = serve_once("HTTP/1.1 204 No Content").await;
        assert_eq!(post_payload(&url, &sample_payload("0.5.0", false, Utc::now())).await, Ok(204));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn error_statuses_are_reported_without_the_url() {
        for (status_line, expected) in [
            ("HTTP/1.1 404 Not Found", "The webhook answered with HTTP 404"),
            ("HTTP/1.1 500 Internal Server Error", "The webhook answered with HTTP 500"),
        ] {
            let (url, server) = serve_once(status_line).await;
            let error = post_payload(&url, &sample_payload("0.5.0", true, Utc::now())).await.unwrap_err();
            assert_eq!(error, expected);
            assert!(!error.contains("secret") && !error.contains("127.0.0.1"));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://127.0.0.1:{}/hook", listener.local_addr().unwrap().port())).unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 65536];
            let _ = socket.read(&mut buffer).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });

        let error = post_payload(&url, &sample_payload("0.5.0", false, Utc::now())).await.unwrap_err();
        assert!(error.contains("redirect") && error.contains("302"), "{error}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn a_refused_connection_is_a_readable_error_without_the_url() {
        // Bind then drop, so the port is very likely closed.
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
        let url = Url::parse(&format!("http://127.0.0.1:{port}/hook?token=secret")).unwrap();

        let error = post_payload(&url, &sample_payload("0.5.0", false, Utc::now())).await.unwrap_err();
        assert_eq!(error, "Could not connect to the webhook URL");
    }

    #[tokio::test]
    async fn a_receiver_that_never_answers_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://127.0.0.1:{}/hook", listener.local_addr().unwrap().port())).unwrap();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let error = post_payload_with_timeout(&url, &sample_payload("0.5.0", false, Utc::now()), Duration::from_secs(1))
            .await
            .unwrap_err();
        assert_eq!(error, "The webhook did not answer within 1 seconds");
        server.abort();
    }
}
