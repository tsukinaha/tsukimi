use std::{
    sync::{
        Mutex,
        OnceLock,
    },
    time::{
        Duration,
        Instant,
    },
};

use hyper_util::client::proxy::matcher::Matcher;
use reqwest::{
    Client,
    Proxy,
};
use url::Url;

const MATCHER_CACHE_TTL: Duration = Duration::from_secs(2);

pub struct ReqClient;

impl ReqClient {
    pub fn build() -> Client {
        crate::platform::configure_reqwest_builder(
            reqwest::Client::builder()
                .user_agent(crate::USER_AGENT.as_str())
                .timeout(Duration::from_secs(30))
                .tcp_nodelay(true)
                .http2_adaptive_window(true)
                .proxy(Proxy::custom(resolve_proxy_for_url)),
        )
        .build()
        .expect("Failed to initialize client")
    }
}

/// Resolves an HTTP/HTTPS proxy URL suitable for mpv's `http-proxy` property.
/// Returns an empty string for direct connections or unsupported schemes (such as SOCKS).
pub fn resolve_mpv_http_proxy(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| resolve_proxy_for_url(&parsed))
        .filter(|proxy| matches!(proxy.scheme(), "http" | "https"))
        .map(|proxy| proxy.to_string())
        .unwrap_or_default()
}

pub fn resolve_proxy_for_url(url: &Url) -> Option<Url> {
    if let Ok(uri) = url.as_str().parse::<http::Uri>()
        && let Some(proxy) = intercept_system_matcher(&uri)
    {
        return Some(proxy);
    }

    #[cfg(target_os = "linux")]
    if let Some(raw) = crate::platform::system_proxy_for_url(url) {
        let normalized = raw
            .strip_prefix("socks://")
            .map(|rest| format!("socks5://{rest}"))
            .unwrap_or(raw);
        return Url::parse(&normalized).ok();
    }

    None
}

fn intercept_system_matcher(uri: &http::Uri) -> Option<Url> {
    static CACHE: OnceLock<Mutex<(Instant, Matcher)>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new((Instant::now(), Matcher::from_system())));
    let mut guard = lock.lock().ok()?;
    if guard.0.elapsed() >= MATCHER_CACHE_TTL {
        *guard = (Instant::now(), Matcher::from_system());
    }
    let intercept = guard.1.intercept(uri)?;
    Url::parse(&intercept.uri().to_string()).ok()
}
