//! A minimal HTTPS client for release checks: rustls with the `ring`
//! provider, certificates verified against the system roots, HTTP/1.1,
//! HTTPS on every redirect hop and no credentials of any kind.
use bc_engine::UpdateError;
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Request, Response, StatusCode, Uri, header};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::timeout;

const USER_AGENT: &str = concat!("better-code-updater/", env!("CARGO_PKG_VERSION"));
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest pause between two chunks of a body.
pub(super) const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(super) struct Http {
    client: Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
    allow_loopback_http: bool,
}

impl Http {
    /// `allow_loopback_http` exists only for tests against a local server.
    pub(super) fn new(allow_loopback_http: bool) -> std::io::Result<Self> {
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_connect_timeout(Some(CONNECT_TIMEOUT));
        // The ring provider GPUI already links. It lacks only post-quantum key
        // exchange, which public release files do not need: their integrity
        // comes from the signed manifest. aws-lc-rs would add a C toolchain.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let builder = HttpsConnectorBuilder::new().with_provider_and_native_roots(provider)?;
        let builder = if allow_loopback_http {
            builder.https_or_http()
        } else {
            builder.https_only()
        };
        let connector = builder.enable_http1().wrap_connector(http);
        Ok(Self {
            client: Client::builder(TokioExecutor::new()).build(connector),
            allow_loopback_http,
        })
    }

    fn allowed(&self, uri: &Uri) -> bool {
        match uri.scheme_str() {
            Some("https") => uri.host().is_some(),
            Some("http") if self.allow_loopback_http => {
                matches!(uri.host(), Some("127.0.0.1" | "localhost" | "[::1]"))
            }
            _ => false,
        }
    }

    /// GET with up to five redirects. Every hop must be HTTPS.
    pub(super) async fn get(
        &self,
        url: &str,
        headers: &[(header::HeaderName, HeaderValue)],
    ) -> Result<Response<Incoming>, UpdateError> {
        let mut uri: Uri = url
            .parse()
            .map_err(|_| UpdateError::Network("nieprawidłowy adres".into()))?;
        for _ in 0..=MAX_REDIRECTS {
            if !self.allowed(&uri) {
                return Err(UpdateError::Network(
                    "adres aktualizacji musi używać HTTPS".into(),
                ));
            }
            let mut request = Request::get(uri.clone())
                .header(header::USER_AGENT, USER_AGENT)
                .body(Empty::new())
                .map_err(|_| UpdateError::Network("nieprawidłowe zapytanie".into()))?;
            for (name, value) in headers {
                request.headers_mut().insert(name, value.clone());
            }
            let response = timeout(RESPONSE_TIMEOUT, self.client.request(request))
                .await
                .map_err(|_| UpdateError::Network("przekroczono czas odpowiedzi".into()))?
                .map_err(|error| UpdateError::Network(connection_error(&error)))?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            uri = redirect(&uri, response.headers())?;
        }
        Err(UpdateError::Network("zbyt wiele przekierowań".into()))
    }
}

fn connection_error(error: &hyper_util::client::legacy::Error) -> String {
    if error.is_connect() {
        "brak połączenia z serwerem".into()
    } else {
        "połączenie przerwane".into()
    }
}

fn redirect(base: &Uri, headers: &HeaderMap) -> Result<Uri, UpdateError> {
    let invalid = || UpdateError::Network("nieprawidłowe przekierowanie".into());
    let location = headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(invalid)?;
    if location.starts_with('/') && !location.starts_with("//") {
        let mut parts = base.clone().into_parts();
        parts.path_and_query = Some(location.parse().map_err(|_| invalid())?);
        return Uri::from_parts(parts).map_err(|_| invalid());
    }
    location.parse().map_err(|_| invalid())
}

/// Map an unsuccessful status. GitHub signals its rate limits with 403 or
/// 429 and `retry-after` or `x-ratelimit-remaining: 0`.
pub(super) fn status_error(response: &Response<Incoming>) -> UpdateError {
    let status = response.status();
    let headers = response.headers();
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let retry_after = text("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    let exhausted = text("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
    if status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN && (exhausted || retry_after.is_some()))
    {
        let reset = text("x-ratelimit-reset")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .and_then(|reset| {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
                Some(Duration::from_secs(reset.saturating_sub(now)))
            });
        return UpdateError::RateLimited {
            retry_after: retry_after.or(reset.filter(|_| exhausted)),
        };
    }
    UpdateError::Network(format!("HTTP {}", status.as_u16()))
}

/// The whole body, refusing anything longer than `limit` bytes.
pub(super) async fn read_limited(
    response: Response<Incoming>,
    limit: usize,
) -> Result<Vec<u8>, UpdateError> {
    let too_large = || UpdateError::Verification("odpowiedź jest za duża".into());
    if content_length(&response).is_some_and(|len| len > limit as u64) {
        return Err(too_large());
    }
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    while let Some(frame) = next_chunk(&mut body).await? {
        if bytes.len() + frame.len() > limit {
            return Err(too_large());
        }
        bytes.extend_from_slice(&frame);
    }
    Ok(bytes)
}

pub(super) fn content_length(response: &Response<Incoming>) -> Option<u64> {
    response
        .headers()
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

/// The next data chunk, `None` at the end of the body.
pub(super) async fn next_chunk(body: &mut Incoming) -> Result<Option<Bytes>, UpdateError> {
    loop {
        let frame = timeout(IDLE_TIMEOUT, body.frame())
            .await
            .map_err(|_| UpdateError::Network("pobieranie wstrzymane".into()))?;
        match frame {
            None => return Ok(None),
            Some(Err(_)) => return Err(UpdateError::Network("połączenie przerwane".into())),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    return Ok(Some(data));
                }
            }
        }
    }
}
