use async_trait::async_trait;
use reqwest::Response;

/// Information about an unsuccessful response.
#[derive(Debug, Clone)]
pub struct NotSuccessResponseInfo {
    pub status_code: u16,
    pub text: String,
}

#[async_trait]
pub trait ResponseExt {
    async fn check_success(self) -> Result<Self, NotSuccessResponseInfo>
    where
        Self: Sized;
}

#[async_trait]
impl ResponseExt for Response {
    async fn check_success(self) -> Result<Self, NotSuccessResponseInfo> {
        let status = self.status();
        if !status.is_success() {
            return Err(NotSuccessResponseInfo {
                status_code: status.as_u16(),
                text: self
                    .text()
                    .await
                    .unwrap_or_else(|_| "Failed to read response text".to_string()),
            });
        }
        Ok(self)
    }
}

/// Talia: the most an answer of 21st Capital's backend may hold (decided
/// 2026-12-01). Its answers are a few kilobytes of JSON; the list of a
/// client's co-signing requests, with their signed files, is the largest.
pub const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;

/// Talia: why an answer's body was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    /// Larger than the cap.
    TooLarge,
    /// The connection failed while reading.
    Failed,
}

/// Talia: an answer's body, read up to `max` bytes and refused beyond, so a
/// broken or hostile server cannot fill the computer's memory (decided
/// 2026-12-01). A stated length over the cap is refused before reading.
pub async fn read_capped(mut response: Response, max: usize) -> Result<Vec<u8>, BodyError> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(BodyError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| BodyError::Failed)? {
        if body.len() + chunk.len() > max {
            return Err(BodyError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Talia: an answer's JSON, read with [`read_capped`]. None when it is too
/// large, cut off or not this JSON.
pub async fn json_capped<T: serde::de::DeserializeOwned>(
    response: Response,
    max: usize,
) -> Option<T> {
    let body = read_capped(response, max).await.ok()?;
    serde_json::from_slice(&body).ok()
}

/// Talia: the most characters of a server's own sentence the client reads.
pub const MAX_SERVER_WORDS: usize = 200;

/// Characters that draw nothing but can hide, join or reorder the words
/// around them: soft hyphen, zero-width and direction marks.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Talia: a server's own sentence as the client may read it (decided
/// 2026-12-01): one line of plain text, at most `MAX_SERVER_WORDS`
/// characters, with no control or direction characters that could hide or
/// reorder words. None when nothing is left to read.
pub fn server_words(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|c| !is_invisible(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= MAX_SERVER_WORDS {
        return Some(line);
    }
    let cut: String = line.chars().take(MAX_SERVER_WORDS - 1).collect();
    Some(format!("{}\u{2026}", cut.trim_end()))
}

/// Only for tests: a one-answer HTTP server on this computer, answering
/// `head` then `body`. Returns its address.
#[cfg(test)]
pub(crate) async fn answer_once(head: String, body: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0u8; 1024];
        let _ = socket.read(&mut request).await;
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.write_all(&body).await;
        let _ = socket.shutdown().await;
    });
    format!("http://{addr}")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(url: &str) -> Response {
        let _ = rustls::crypto::ring::default_provider().install_default();
        reqwest::Client::new().get(url).send().await.unwrap()
    }

    #[tokio::test]
    async fn an_answer_within_the_cap_is_read_whole() {
        let body = b"{\"ok\":true}".to_vec();
        let url = answer_once(
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()),
            body.clone(),
        )
        .await;
        assert_eq!(read_capped(get(&url).await, 64).await, Ok(body));
    }

    #[tokio::test]
    async fn a_stated_length_over_the_cap_is_refused() {
        let url = answer_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 65\r\n\r\n".to_string(),
            vec![b'a'; 65],
        )
        .await;
        assert_eq!(
            read_capped(get(&url).await, 64).await,
            Err(BodyError::TooLarge)
        );
    }

    #[tokio::test]
    async fn an_answer_without_a_length_stops_at_the_cap() {
        // No length: the body runs until the server hangs up.
        let url = answer_once(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_string(),
            vec![b'a'; 100_000],
        )
        .await;
        assert_eq!(
            read_capped(get(&url).await, 1_000).await,
            Err(BodyError::TooLarge)
        );
    }

    #[test]
    fn a_servers_words_are_one_short_plain_line() {
        assert_eq!(
            server_words("  The limit\nis reached.\t "),
            Some("The limit is reached.".to_string())
        );
        // Direction and zero-width marks cannot reorder or hide words.
        assert_eq!(
            server_words("Send to \u{202E}1cb\u{202C} now\u{200B}"),
            Some("Send to 1cb now".to_string())
        );
        assert_eq!(server_words("\u{7}\u{200F} \n"), None);
        assert_eq!(server_words(""), None);

        let long = "word ".repeat(100);
        let shown = server_words(&long).unwrap();
        assert_eq!(shown.chars().count(), MAX_SERVER_WORDS);
        assert!(shown.ends_with("word\u{2026}") || shown.ends_with("wor\u{2026}"));
        // Exactly at the cap: kept whole.
        let exact = "a".repeat(MAX_SERVER_WORDS);
        assert_eq!(server_words(&exact), Some(exact.clone()));
    }
}
