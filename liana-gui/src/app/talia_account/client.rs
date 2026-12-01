//! The 21st Capital account session, as Talia for iPhone keeps it (decided
//! 2026-11-30): sign in with an emailed code (and the authenticator code when
//! the account has two-factor), a 24 hour access token and a refresh token.
//!
//! The refresh token is single-use: every refresh answers a new one, and the
//! one that was sent is dead from then on. So a refreshed session is saved to
//! the secure store before its access token is used, and a refresh that fails
//! for want of a network keeps the session (only a refusal of the refresh
//! token forgets it, as on the iPhone).
//!
//! The network and the store are traits, so the tests run the rules against
//! a mock server and a mock store. One lock serialises every use of the
//! session in this process: two refreshes at once would burn the token.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long an access token lives (the backend's 24 h).
pub const ACCESS_TOKEN_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// How long sign-out waits for the server before it signs out here.
pub const LOGOUT_TIMEOUT: Duration = Duration::from_secs(8);

pub const REFRESH_PATH: &str = "/api/auth/token/refresh/";
pub const LOGOUT_PATH: &str = "/api/auth/logout/";

/// The signed-in session. Its tokens never reach a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Unix ms after which the access token is taken to be dead.
    pub expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("email", &self.email)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Who is signed in, for the screens: never a token.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Who {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
}

impl Session {
    pub fn who(&self) -> Who {
        Who {
            email: self.email.clone().unwrap_or_default(),
            first_name: self.first_name.clone().unwrap_or_default(),
            last_name: self.last_name.clone().unwrap_or_default(),
        }
    }
}

/// The operating system's secure store failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(pub String);

/// Where the session is kept: the Keychain on macOS, the Credential Manager
/// on Windows (see `store`). Never a plain file.
pub trait SessionStore: Send + Sync {
    fn read(&self) -> Result<Option<String>, StoreError>;
    fn write(&self, value: &str) -> Result<(), StoreError>;
    fn delete(&self) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
    Put,
    Delete,
}

/// One call to the backend: a path under its address.
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub body: Option<Value>,
    /// The `Authorization: Bearer` token; filled in by the client.
    pub bearer: Option<String>,
    pub timeout: Option<Duration>,
    /// The largest answer taken; `MAX_ANSWER_BYTES` when None (decided
    /// 2026-12-01).
    pub max_bytes: Option<usize>,
}

/// Talia: a request in the log never shows its body or token (decided
/// 2026-12-01).
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Request {
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: Method::Get,
            path: path.into(),
            body: None,
            bearer: None,
            timeout: None,
            max_bytes: None,
        }
    }

    pub fn post(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: Method::Post,
            path: path.into(),
            body: Some(body),
            bearer: None,
            timeout: None,
            max_bytes: None,
        }
    }

    pub fn patch(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: Method::Patch,
            path: path.into(),
            body: Some(body),
            bearer: None,
            timeout: None,
            max_bytes: None,
        }
    }

    pub fn put(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: Method::Put,
            path: path.into(),
            body: Some(body),
            bearer: None,
            timeout: None,
            max_bytes: None,
        }
    }

    pub fn delete(path: impl Into<String>) -> Self {
        Self {
            method: Method::Delete,
            path: path.into(),
            body: None,
            bearer: None,
            timeout: None,
            max_bytes: None,
        }
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.bearer = Some(token.to_string());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

/// No answer at all: offline, the name did not resolve, a timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreachable;

#[async_trait]
pub trait Transport: Send + Sync {
    async fn send(&self, request: Request) -> Result<Response, Unreachable>;
}

/// Why an account call did not give its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountError {
    /// Offline, or the server is down (no answer, or a 5xx).
    Unreachable,
    /// Not signed in.
    SignedOut,
    /// The server refused the session: it is forgotten, sign in again.
    Expired,
    TooManyAttempts,
    InvalidCode,
    WrongAuthenticatorCode,
    WrongRecoveryCode,
    MfaWithoutToken,
    NoAccessToken,
    /// The secure store failed.
    Store,
    /// Any other refusal, with the status, for the screen's own sentence.
    Status(u16),
    /// A refusal with the backend's own error code and sentence, when it
    /// sent them (co-signing limits, vault owners, bookings).
    Refused {
        status: u16,
        code: Option<String>,
        message: Option<String>,
    },
}

/// What one refresh attempt proved. Only a refusal of the refresh token is a
/// reason to forget the session; a missing network or a server error is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Rejected,
    Unavailable,
}

/// The refresh endpoint's status, read: 400, 401 and 403 mean this refresh
/// token is dead; anything else that is no success means try again later.
pub fn refresh_status_verdict(status: u16) -> Verdict {
    match status {
        200..=299 => Verdict::Ok,
        400 | 401 | 403 => Verdict::Rejected,
        _ => Verdict::Unavailable,
    }
}

/// The two tokens of an answer, in either of the names the backend uses.
pub fn parse_tokens(body: &Value) -> Option<(String, Option<String>)> {
    let field = |a: &str, b: &str| {
        body.get(a)
            .or_else(|| body.get(b))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let access = field("access_token", "access")?;
    Some((access, field("refresh_token", "refresh")))
}

/// A session from a sign-in answer, or `None` when it holds no access token.
pub fn session_from_answer(body: &Value, fallback_email: &str, now_ms: i64) -> Option<Session> {
    let (access_token, refresh_token) = parse_tokens(body)?;
    let user = body.get("user");
    let field = |name: &str| {
        user.and_then(|u| u.get(name))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(Session {
        access_token,
        refresh_token,
        expires_at: now_ms + ACCESS_TOKEN_TTL_MS,
        email: field("email").or_else(|| Some(fallback_email.to_string())),
        first_name: field("first_name"),
        last_name: field("last_name"),
    })
}

/// What a sign-in step answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    /// Signed in; the session is saved.
    Done(Who),
    /// The account has two-factor: finish with the authenticator code (or a
    /// recovery code) and this temporary token.
    NeedsAuthenticator { temp_token: String },
}

/// What [`Client::check`] found in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stored {
    None,
    SignedIn(Who),
    /// The server refused the refresh token: the session is forgotten.
    Expired,
}

enum Refresh {
    Ok(Session),
    Rejected,
    Unavailable,
    StoreFailed,
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

pub struct Client {
    transport: Arc<dyn Transport>,
    store: Arc<dyn SessionStore>,
    clock: Clock,
    lock: tokio::sync::Mutex<()>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// A status of 500 and over is the server being down, which the screens
/// treat as being offline: a plain message and Try again.
pub fn server_down(status: u16) -> bool {
    status >= 500
}

impl Client {
    pub fn new(transport: Arc<dyn Transport>, store: Arc<dyn SessionStore>) -> Self {
        Self::with_clock(transport, store, Box::new(now_ms))
    }

    pub fn with_clock(
        transport: Arc<dyn Transport>,
        store: Arc<dyn SessionStore>,
        clock: Clock,
    ) -> Self {
        Self {
            transport,
            store,
            clock,
            lock: tokio::sync::Mutex::new(()),
        }
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    /// The stored session. One that cannot be read is forgotten.
    fn read_stored(&self) -> Result<Option<Session>, AccountError> {
        let Some(raw) = self.store.read().map_err(|e| {
            tracing::warn!("21st Capital session store: {}", e.0);
            AccountError::Store
        })?
        else {
            return Ok(None);
        };
        match serde_json::from_str::<Session>(&raw) {
            Ok(session) if !session.access_token.is_empty() => Ok(Some(session)),
            _ => {
                let _ = self.store.delete();
                Ok(None)
            }
        }
    }

    fn save(&self, session: &Session) -> Result<(), AccountError> {
        let raw = serde_json::to_string(session).map_err(|_| AccountError::Store)?;
        self.store.write(&raw).map_err(|e| {
            tracing::warn!("21st Capital session store: {}", e.0);
            AccountError::Store
        })
    }

    fn forget(&self) {
        if let Err(e) = self.store.delete() {
            tracing::warn!("21st Capital session store: {}", e.0);
        }
    }

    /// One call; a server that is down reads as unreachable.
    async fn send(&self, request: Request) -> Result<Response, AccountError> {
        let response = self
            .transport
            .send(request)
            .await
            .map_err(|_| AccountError::Unreachable)?;
        if server_down(response.status) {
            tracing::warn!("21st Capital answered {}", response.status);
            return Err(AccountError::Unreachable);
        }
        Ok(response)
    }

    /// Spend the refresh token. The new pair is saved before this returns,
    /// so no caller can use a token the store does not hold.
    async fn refresh(&self, session: &Session) -> Refresh {
        let Some(token) = &session.refresh_token else {
            return Refresh::Rejected;
        };
        let request = Request::post(REFRESH_PATH, serde_json::json!({ "refresh_token": token }));
        let Ok(response) = self.transport.send(request).await else {
            return Refresh::Unavailable;
        };
        match refresh_status_verdict(response.status) {
            Verdict::Rejected => return Refresh::Rejected,
            Verdict::Unavailable => return Refresh::Unavailable,
            Verdict::Ok => {}
        }
        let Some((access_token, refresh_token)) = parse_tokens(&response.json()) else {
            return Refresh::Unavailable;
        };
        let next = Session {
            access_token,
            refresh_token: refresh_token.or_else(|| session.refresh_token.clone()),
            expires_at: self.now() + ACCESS_TOKEN_TTL_MS,
            ..session.clone()
        };
        match self.save(&next) {
            Ok(()) => Refresh::Ok(next),
            Err(_) => Refresh::StoreFailed,
        }
    }

    /// The refresh token was refused: forget the session, unless a newer one
    /// was saved meanwhile (a fresh sign-in), which stands.
    fn rejected(&self, session: &Session) -> Result<Session, AccountError> {
        if let Ok(Some(current)) = self.read_stored() {
            if current.refresh_token != session.refresh_token && current.expires_at > self.now() {
                return Ok(current);
            }
        }
        self.forget();
        Err(AccountError::Expired)
    }

    /// A session whose access token is alive by the clock, refreshed first
    /// when it is not.
    async fn usable_session(&self) -> Result<Session, AccountError> {
        let _guard = self.lock.lock().await;
        let session = self.read_stored()?.ok_or(AccountError::SignedOut)?;
        if session.expires_at > self.now() {
            return Ok(session);
        }
        match self.refresh(&session).await {
            Refresh::Ok(next) => Ok(next),
            Refresh::Rejected => self.rejected(&session),
            Refresh::Unavailable => Err(AccountError::Unreachable),
            Refresh::StoreFailed => Err(AccountError::Store),
        }
    }

    /// The server answered 401 to `used`: refresh once, unless another call
    /// already did (then the stored session is the newer one).
    async fn after_unauthorized(&self, used: &Session) -> Result<Session, AccountError> {
        let _guard = self.lock.lock().await;
        let session = self.read_stored()?.ok_or(AccountError::SignedOut)?;
        if session.access_token != used.access_token {
            return Ok(session);
        }
        match self.refresh(&session).await {
            Refresh::Ok(next) => Ok(next),
            Refresh::Rejected => self.rejected(&session),
            Refresh::Unavailable => Err(AccountError::Unreachable),
            Refresh::StoreFailed => Err(AccountError::Store),
        }
    }

    /// A call as the signed-in client: a 401 refreshes the session and tries
    /// once more; a second 401 means the server no longer takes this session.
    pub async fn authed(&self, request: Request) -> Result<Response, AccountError> {
        let session = self.usable_session().await?;
        let first = self
            .send(request.clone().bearer(&session.access_token))
            .await?;
        if first.status != 401 {
            return Ok(first);
        }
        let session = self.after_unauthorized(&session).await?;
        let second = self.send(request.bearer(&session.access_token)).await?;
        if second.status == 401 {
            let _guard = self.lock.lock().await;
            if let Ok(Some(current)) = self.read_stored() {
                if current.access_token == session.access_token {
                    self.forget();
                }
            }
            return Err(AccountError::Expired);
        }
        Ok(second)
    }

    /// Who is signed in, as the store says. A session past its 24 hours is
    /// refreshed; offline it still counts as signed in (the pages say they
    /// cannot reach us), and only a refused refresh signs out.
    pub async fn check(&self) -> Result<Stored, AccountError> {
        let _guard = self.lock.lock().await;
        let Some(session) = self.read_stored()? else {
            return Ok(Stored::None);
        };
        if session.expires_at > self.now() {
            return Ok(Stored::SignedIn(session.who()));
        }
        match self.refresh(&session).await {
            Refresh::Ok(next) => Ok(Stored::SignedIn(next.who())),
            Refresh::Unavailable => Ok(Stored::SignedIn(session.who())),
            Refresh::Rejected => match self.rejected(&session) {
                Ok(current) => Ok(Stored::SignedIn(current.who())),
                Err(_) => Ok(Stored::Expired),
            },
            Refresh::StoreFailed => Err(AccountError::Store),
        }
    }

    /// Keep a session a sign-in step answered.
    pub async fn keep(&self, session: Session) -> Result<Who, AccountError> {
        let _guard = self.lock.lock().await;
        self.save(&session)?;
        Ok(session.who())
    }

    /// A call before sign-in (no token).
    pub async fn public(&self, request: Request) -> Result<Response, AccountError> {
        self.send(request).await
    }

    pub fn now_ms(&self) -> i64 {
        self.now()
    }

    /// Sign out: ask the backend to revoke the refresh token, then forget the
    /// session here whatever it answered (offline, a timeout or an older
    /// backend must never keep anyone signed in).
    pub async fn log_out(&self) {
        let _guard = self.lock.lock().await;
        if let Ok(Some(session)) = self.read_stored() {
            let body = match &session.refresh_token {
                Some(token) => serde_json::json!({ "refresh_token": token }),
                None => serde_json::json!({}),
            };
            let mut request = Request::post(LOGOUT_PATH, body).bearer(&session.access_token);
            request.timeout = Some(LOGOUT_TIMEOUT);
            let _ = tokio::time::timeout(LOGOUT_TIMEOUT, self.transport.send(request)).await;
        }
        self.forget();
    }
}

#[cfg(test)]
pub mod mock {
    //! A mock server and a mock store for the tests. Both write to one log,
    //! so a test can tell what happened first.

    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    use super::*;

    #[derive(Default)]
    pub struct Log(pub Mutex<Vec<String>>);

    impl Log {
        pub fn push(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }
        pub fn lines(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    pub struct MemoryStore {
        pub value: Mutex<Option<String>>,
        pub log: Arc<Log>,
        pub fail_writes: bool,
    }

    impl MemoryStore {
        pub fn new(log: Arc<Log>) -> Self {
            Self {
                value: Mutex::new(None),
                log,
                fail_writes: false,
            }
        }

        pub fn session(&self) -> Option<Session> {
            self.value
                .lock()
                .unwrap()
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
        }

        pub fn put(&self, session: &Session) {
            *self.value.lock().unwrap() = Some(serde_json::to_string(session).unwrap());
        }
    }

    impl SessionStore for MemoryStore {
        fn read(&self) -> Result<Option<String>, StoreError> {
            Ok(self.value.lock().unwrap().clone())
        }
        fn write(&self, value: &str) -> Result<(), StoreError> {
            if self.fail_writes {
                return Err(StoreError("refused".into()));
            }
            let saved: Session = serde_json::from_str(value).unwrap();
            self.log.push(format!("store {}", saved.access_token));
            *self.value.lock().unwrap() = Some(value.to_string());
            Ok(())
        }
        fn delete(&self) -> Result<(), StoreError> {
            self.log.push("store cleared".into());
            *self.value.lock().unwrap() = None;
            Ok(())
        }
    }

    /// Answers queued in order; `None` is no answer at all (offline).
    pub struct MockServer {
        pub answers: Mutex<VecDeque<Option<Response>>>,
        pub requests: Mutex<Vec<Request>>,
        pub log: Arc<Log>,
    }

    impl MockServer {
        pub fn new(log: Arc<Log>) -> Self {
            Self {
                answers: Mutex::new(VecDeque::new()),
                requests: Mutex::new(Vec::new()),
                log,
            }
        }

        pub fn answer(&self, status: u16, body: Value) {
            self.answers.lock().unwrap().push_back(Some(Response {
                status,
                body: serde_json::to_vec(&body).unwrap(),
            }));
        }

        pub fn offline(&self) {
            self.answers.lock().unwrap().push_back(None);
        }

        pub fn requests(&self) -> Vec<Request> {
            self.requests.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Transport for MockServer {
        async fn send(&self, request: Request) -> Result<Response, Unreachable> {
            self.log.push(format!(
                "send {} {}",
                request.path,
                request.bearer.clone().unwrap_or_default()
            ));
            self.requests.lock().unwrap().push(request);
            self.answers
                .lock()
                .unwrap()
                .pop_front()
                .expect("an answer for every request")
                .ok_or(Unreachable)
        }
    }

    pub const NOW: i64 = 1_800_000_000_000;

    pub fn session(access: &str, refresh: &str, expires_at: i64) -> Session {
        Session {
            access_token: access.into(),
            refresh_token: Some(refresh.into()),
            expires_at,
            email: Some("ada@example.com".into()),
            first_name: Some("Ada".into()),
            last_name: Some("Example".into()),
        }
    }

    pub fn rig() -> (Client, Arc<MockServer>, Arc<MemoryStore>, Arc<Log>) {
        let log = Arc::new(Log::default());
        let server = Arc::new(MockServer::new(log.clone()));
        let store = Arc::new(MemoryStore::new(log.clone()));
        let client = Client::with_clock(server.clone(), store.clone(), Box::new(|| NOW));
        (client, server, store, log)
    }
}

#[cfg(test)]
mod tests {
    use super::mock::*;
    use super::*;
    use serde_json::json;

    #[test]
    fn session_round_trips_through_the_store() {
        let log = Arc::new(Log::default());
        let store = MemoryStore::new(log);
        let saved = session("a1", "r1", NOW + 5);
        store
            .write(&serde_json::to_string(&saved).unwrap())
            .unwrap();
        let raw = store.read().unwrap().unwrap();
        let back: Session = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, saved);
        // The phone's names, so a session reads the same on both.
        assert!(raw.contains("\"accessToken\""));
        assert!(raw.contains("\"refreshToken\""));
        assert!(raw.contains("\"expiresAt\""));
        store.delete().unwrap();
        assert_eq!(store.read().unwrap(), None);
    }

    #[test]
    fn tokens_never_reach_a_log() {
        let shown = format!("{:?}", session("secret-access", "secret-refresh", NOW));
        assert!(!shown.contains("secret"));
        assert!(shown.contains("ada@example.com"));
        // Nor does a request's token or body.
        let request = Request::post("/api/auth/verify/", json!({"code": "secret-code"}))
            .bearer("secret-token");
        let shown = format!("{request:?}");
        assert!(!shown.contains("secret"));
        assert!(shown.contains("/api/auth/verify/"));
    }

    #[tokio::test]
    async fn an_unreadable_stored_session_is_forgotten() {
        let (client, _server, store, _log) = rig();
        *store.value.lock().unwrap() = Some("not json".into());
        assert_eq!(client.check().await, Ok(Stored::None));
        assert_eq!(store.read().unwrap(), None);
    }

    #[test]
    fn refresh_verdicts_follow_the_phone() {
        assert_eq!(refresh_status_verdict(200), Verdict::Ok);
        assert_eq!(refresh_status_verdict(201), Verdict::Ok);
        for dead in [400, 401, 403] {
            assert_eq!(refresh_status_verdict(dead), Verdict::Rejected);
        }
        for later in [404, 429, 500, 502, 503] {
            assert_eq!(refresh_status_verdict(later), Verdict::Unavailable);
        }
    }

    #[test]
    fn tokens_are_read_under_either_name() {
        assert_eq!(
            parse_tokens(&json!({"access_token": "a", "refresh_token": "r"})),
            Some(("a".into(), Some("r".into())))
        );
        assert_eq!(
            parse_tokens(&json!({"access": "a", "refresh": "r"})),
            Some(("a".into(), Some("r".into())))
        );
        assert_eq!(
            parse_tokens(&json!({"access": "a"})),
            Some(("a".into(), None))
        );
        assert_eq!(parse_tokens(&json!({"refresh": "r"})), None);
        assert_eq!(parse_tokens(&json!({"access": ""})), None);
    }

    #[test]
    fn a_sign_in_answer_makes_a_session() {
        let body = json!({
            "access_token": "a", "refresh_token": "r",
            "user": {"email": "ada@example.com", "first_name": "Ada", "last_name": ""}
        });
        let s = session_from_answer(&body, "typed@example.com", NOW).unwrap();
        assert_eq!(s.expires_at, NOW + ACCESS_TOKEN_TTL_MS);
        assert_eq!(s.email.as_deref(), Some("ada@example.com"));
        assert_eq!(s.first_name.as_deref(), Some("Ada"));
        assert_eq!(s.last_name, None);
        // No user in the answer: the address typed stands.
        let s = session_from_answer(&json!({"access": "a"}), "typed@example.com", NOW).unwrap();
        assert_eq!(s.email.as_deref(), Some("typed@example.com"));
        assert!(session_from_answer(&json!({"user": {}}), "x", NOW).is_none());
    }

    #[tokio::test]
    async fn a_live_session_is_used_as_it_is() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(200, json!({"ok": true}));
        let r = client.authed(Request::get("/x/")).await.unwrap();
        assert_eq!(r.status, 200);
        let sent = server.requests();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].bearer.as_deref(), Some("a1"));
    }

    #[tokio::test]
    async fn the_rotated_refresh_token_is_saved_before_it_is_used() {
        let (client, server, store, log) = rig();
        store.put(&session("a1", "r1", NOW - 1));
        server.answer(200, json!({"access": "a2", "refresh": "r2"}));
        server.answer(200, json!({}));
        client.authed(Request::get("/x/")).await.unwrap();
        assert_eq!(
            log.lines(),
            vec![
                format!("send {REFRESH_PATH} "),
                "store a2".to_string(),
                "send /x/ a2".to_string(),
            ]
        );
        let sent = server.requests();
        assert_eq!(sent[0].body, Some(json!({"refresh_token": "r1"})));
        let kept = store.session().unwrap();
        assert_eq!(kept.access_token, "a2");
        assert_eq!(kept.refresh_token.as_deref(), Some("r2"));
        assert_eq!(kept.expires_at, NOW + ACCESS_TOKEN_TTL_MS);
        // Who signed in stays.
        assert_eq!(kept.email.as_deref(), Some("ada@example.com"));
    }

    #[tokio::test]
    async fn a_refresh_that_cannot_be_saved_is_not_used() {
        let log = Arc::new(Log::default());
        let server = Arc::new(MockServer::new(log.clone()));
        let mut store = MemoryStore::new(log.clone());
        store.fail_writes = true;
        store.put(&session("a1", "r1", NOW - 1));
        let client = Client::with_clock(server.clone(), Arc::new(store), Box::new(|| NOW));
        server.answer(200, json!({"access": "a2", "refresh": "r2"}));
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::Store)
        );
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn a_401_refreshes_and_tries_again() {
        let (client, server, store, log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(401, json!({}));
        server.answer(200, json!({"access_token": "a2", "refresh_token": "r2"}));
        server.answer(200, json!({"profile": {}}));
        let r = client.authed(Request::get("/x/")).await.unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(
            log.lines(),
            vec![
                "send /x/ a1".to_string(),
                format!("send {REFRESH_PATH} "),
                "store a2".to_string(),
                "send /x/ a2".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn a_refused_refresh_signs_out() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(401, json!({}));
        server.answer(401, json!({"detail": "Token is blacklisted"}));
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::Expired)
        );
        assert_eq!(store.read().unwrap(), None);
        // Signed out now: nothing more is sent.
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::SignedOut)
        );
    }

    #[tokio::test]
    async fn an_expired_session_with_a_refused_refresh_reads_expired() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW - 1));
        server.answer(403, json!({}));
        assert_eq!(client.check().await, Ok(Stored::Expired));
        assert_eq!(store.read().unwrap(), None);
    }

    #[tokio::test]
    async fn offline_keeps_the_session() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW - 1));
        server.offline();
        // Still signed in on the Settings page...
        assert!(matches!(client.check().await, Ok(Stored::SignedIn(_))));
        // ...and a page says it cannot reach us, keeping the session.
        server.offline();
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::Unreachable)
        );
        assert_eq!(
            store.session().unwrap().refresh_token.as_deref(),
            Some("r1")
        );
        // A server error is no refusal either.
        server.answer(502, json!({}));
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::Unreachable)
        );
        assert!(store.session().is_some());
    }

    #[tokio::test]
    async fn a_second_401_after_a_good_refresh_signs_out() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(401, json!({}));
        server.answer(200, json!({"access": "a2", "refresh": "r2"}));
        server.answer(401, json!({}));
        assert_eq!(
            client.authed(Request::get("/x/")).await,
            Err(AccountError::Expired)
        );
        assert_eq!(store.read().unwrap(), None);
    }

    #[tokio::test]
    async fn a_newer_session_saved_meanwhile_stands() {
        let (client, server, store, _log) = rig();
        let old = session("a1", "r1", NOW - 1);
        store.put(&old);
        // The refusal of r1 arrives after a fresh sign-in saved r9.
        server.answer(401, json!({}));
        let rejected = client.refresh(&old).await;
        assert!(matches!(rejected, Refresh::Rejected));
        store.put(&session("a9", "r9", NOW + 1000));
        assert_eq!(client.rejected(&old).unwrap().access_token, "a9");
        assert!(store.session().is_some());
    }

    #[tokio::test]
    async fn log_out_revokes_then_forgets_even_offline() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(200, json!({}));
        client.log_out().await;
        let sent = server.requests();
        assert_eq!(sent[0].path, LOGOUT_PATH);
        assert_eq!(sent[0].bearer.as_deref(), Some("a1"));
        assert_eq!(sent[0].body, Some(json!({"refresh_token": "r1"})));
        assert_eq!(store.read().unwrap(), None);

        store.put(&session("a1", "r1", NOW + 1000));
        server.offline();
        client.log_out().await;
        assert_eq!(store.read().unwrap(), None);
    }
}
