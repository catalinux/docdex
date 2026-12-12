//! Preview the application fields of a request without exposing their values.
//! Authorization belongs to the caller. A preview never grants permission.
use anyhow::{ensure, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::{Request, RequestBuilder, Response};
use serde::Serialize;
use serde_json::Value;
use url::Url;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Purpose {
    Discovery,
    AnswerCache,
    Inference,
    Embedding,
    Registration,
    Telemetry,
    Unclassified,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Policy {
    pub allowed: bool,
    pub offline: bool,
}

#[derive(Clone, Copy, Debug, Serialize, thiserror::Error, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EgressError {
    #[error("external request denied")]
    Denied,
    #[error("external request blocked while offline")]
    Offline,
    #[error("invalid destination")]
    #[serde(rename = "invalid destination")]
    InvalidDestination,
    #[error("sensitive content")]
    #[serde(rename = "sensitive content")]
    Sensitive,
    #[error("uninspectable payload")]
    InvalidPayload,
}

impl Policy {
    fn with_environment(self) -> Self {
        Self {
            allowed: self.allowed && !enabled("DOCDEX_EGRESS_DENY"),
            offline: self.offline || enabled("DOCDEX_OFFLINE"),
        }
    }

    pub(crate) fn runtime() -> Self {
        Self {
            allowed: true,
            offline: false,
        }
        .with_environment()
    }

    fn check(self, local: bool, secret: bool) -> std::result::Result<(), EgressError> {
        if !self.allowed {
            return Err(EgressError::Denied);
        }
        if !local && self.offline {
            return Err(EgressError::Offline);
        }
        if !local && secret {
            return Err(EgressError::Sensitive);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Manifest {
    pub purpose: Purpose,
    pub destination: String,
    pub method: String,
    pub policy: Policy,
    pub fields: Vec<String>,
    pub body_bytes: usize,
    pub query_bytes: usize,
    pub blocked_by: Option<EgressError>,
}

fn enabled(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|s| {
        !matches!(
            s.to_string_lossy().trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        )
    })
}

fn local_llm(purpose: Purpose, url: &Url) -> bool {
    matches!(purpose, Purpose::Inference | Purpose::Embedding)
        && match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain("localhost")) => true,
            _ => false,
        }
}

fn sensitive(s: &str) -> bool {
    static EXTRA: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"(?i)\bsk-[a-z0-9_-]{10,}|\bgh[pousr]_[a-z0-9]{16,}|-----BEGIN [A-Z ]*PRIVATE KEY-----",
        )
        .unwrap()
    });
    EXTRA.is_match(s)
        || crate::personal_preferences::TRANSCRIPT_SECRET_PATTERNS
            .iter()
            .any(|r| r.is_match(s))
}

fn secret_field(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().replace('-', "_").as_str(),
        "password"
            | "passwd"
            | "secret"
            | "token"
            | "api_key"
            | "apikey"
            | "access_token"
            | "refresh_token"
            | "private_key"
            | "authorization"
    )
}

fn contains_secret(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(contains_secret),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| secret_field(k) || sensitive(k) || contains_secret(v)),
        Value::String(s) => sensitive(s),
        _ => false,
    }
}

pub(crate) fn check_external(text: &str) -> Result<()> {
    Policy::runtime().check(false, sensitive(text))?;
    Ok(())
}

fn ollama_loopback(host: &str) -> bool {
    let address = if host.contains("://") {
        host.to_owned()
    } else {
        format!("http://{host}")
    };
    Url::parse(&address).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && local_llm(Purpose::Inference, &url)
    })
}

pub(crate) fn check_ollama_cli(prompt: &str) -> Result<()> {
    let local = match std::env::var("OLLAMA_HOST") {
        Ok(host) => ollama_loopback(host.trim()),
        Err(std::env::VarError::NotPresent) => true,
        Err(_) => false,
    };
    Policy::runtime().check(local, !local && sensitive(prompt))?;
    Ok(())
}

#[cfg(test)]
pub(crate) static PACKAGE_INSPECTIONS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn inspect_package(encoded: &str) -> Result<bool> {
    #[cfg(test)]
    PACKAGE_INSPECTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    use base64::Engine as _;
    use std::io::Read;
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    let decoder = flate2::read::MultiGzDecoder::new(bytes.as_slice());
    let mut plain = Vec::new();
    const MAX: u64 = 64 * 1024 * 1024;
    decoder.take(MAX + 1).read_to_end(&mut plain)?;
    ensure!(
        plain.len() as u64 <= MAX,
        "telemetry package too large to inspect"
    );
    let payload: Value = serde_json::from_slice(&plain)?;
    ensure!(payload.is_object(), "invalid telemetry package");
    Ok(contains_secret(&payload))
}

impl Manifest {
    fn check(&self) -> Result<()> {
        if let Some(reason) = self.blocked_by {
            return Err(reason.into());
        }
        Ok(())
    }

    fn inspect(
        purpose: Purpose,
        policy: Policy,
        url: &Url,
        method: &str,
        body: &[u8],
    ) -> Result<Self> {
        let mut fields = Vec::new();
        let mut secret = false;
        for (key, value) in url.query_pairs() {
            secret |= secret_field(&key) || sensitive(&key) || sensitive(&value);
            fields.push(masked_field("query", &key));
        }
        if !body.is_empty() {
            let value: Value =
                serde_json::from_slice(body).map_err(|_| anyhow::anyhow!("invalid egress JSON"))?;
            let object = value
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("expected egress object"))?;
            for (key, value) in object {
                fields.push(masked_field("body", key));
                // Provider credentials are protocol fields, never previewed as data.
                match (purpose, key.as_str()) {
                    (Purpose::Telemetry, "payload_base64") => {
                        secret |= inspect_package(value.as_str().unwrap_or_default())
                            .map_err(|_| EgressError::InvalidPayload)?;
                    }
                    (Purpose::Telemetry, "consent_token" | "signature_base64")
                    | (Purpose::Discovery, "api_key")
                        if value.is_string() => {}
                    _ => secret |= secret_field(key) || sensitive(key) || contains_secret(value),
                }
            }
        }
        let registered = matches!(
            purpose,
            Purpose::Discovery
                | Purpose::AnswerCache
                | Purpose::Inference
                | Purpose::Embedding
                | Purpose::Registration
                | Purpose::Telemetry
        );
        let blocked_by = if !registered || !policy.allowed {
            Some(EgressError::Denied)
        } else if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            Some(EgressError::InvalidDestination)
        } else {
            policy.check(local_llm(purpose, url), secret).err()
        };
        Ok(Self {
            purpose,
            policy,
            destination: url.origin().ascii_serialization(),
            method: method.into(),
            fields,
            body_bytes: body.len(),
            query_bytes: url.query().map_or(0, str::len),
            blocked_by,
        })
    }
}

fn masked_field(section: &str, key: &str) -> String {
    let name = if key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !sensitive(key)
    {
        key
    } else {
        "[masked]"
    };
    format!("{section}.{name}=[masked]")
}

/// Apply process restrictions to the caller's policy without performing I/O.
pub fn preview(request: &Request, purpose: Purpose, policy: Policy) -> Result<Manifest> {
    preview_with_policy(request, purpose, policy.with_environment())
}

fn preview_with_policy(request: &Request, purpose: Purpose, policy: Policy) -> Result<Manifest> {
    let bytes = match request.body() {
        Some(body) => body
            .as_bytes()
            .ok_or_else(|| anyhow::anyhow!("streaming request cannot be inspected"))?,
        None => &[],
    };
    let mut manifest = Manifest::inspect(
        purpose,
        policy,
        request.url(),
        request.method().as_str(),
        bytes,
    )?;
    for key in request.headers().keys() {
        manifest.fields.push(masked_field("header", key.as_str()));
    }
    manifest.fields.sort();
    Ok(manifest)
}

pub(crate) fn check_ollama(host: &str, purpose: Purpose, body: &[u8]) -> Result<()> {
    let url = Url::parse(&format!("http://{host}"))?;
    let policy = Policy::runtime();
    if local_llm(purpose, &url) && policy.allowed {
        return Ok(());
    }
    Manifest::inspect(purpose, policy, &url, "POST", body)?.check()
}

fn dispatch<T>(
    request: Request,
    purpose: Purpose,
    policy: Policy,
    transport: impl FnOnce(Request) -> T,
) -> Result<T> {
    let manifest = preview_with_policy(&request, purpose, policy)?;
    manifest.check()?;
    Ok(transport(request))
}

/// Own the exact buffered request that passed inspection. No caller can replace
/// the destination, headers or body between attempts, or reuse a grant later.
pub(crate) struct TelemetryUpload {
    client: reqwest::Client,
    request: Request,
}

impl TelemetryUpload {
    pub(crate) fn prepare(builder: RequestBuilder) -> Result<Self> {
        let (client, request) = builder.build_split();
        let request = request.map_err(|_| EgressError::InvalidDestination)?;
        let policy = Policy::runtime();
        policy.check(false, false)?;
        preview_with_policy(&request, Purpose::Telemetry, policy)?.check()?;
        Ok(Self { client, request })
    }

    pub(crate) async fn send(&self) -> Result<Response> {
        // Telemetry is always external, including when a local proxy is used.
        let request = self
            .request
            .try_clone()
            .ok_or(EgressError::InvalidPayload)?;
        Policy::runtime().check(false, false)?;
        Ok(self
            .client
            .execute(request)
            .await
            .map_err(reqwest::Error::without_url)?)
    }
}

pub(crate) trait CheckedRequest {
    async fn send_checked(self, purpose: Purpose) -> Result<Response>;
}

impl CheckedRequest for RequestBuilder {
    async fn send_checked(self, purpose: Purpose) -> Result<Response> {
        let (client, request) = self.build_split();
        let request = request.map_err(|_| anyhow::anyhow!("invalid outbound request"))?;
        // Only existing, already enabled transports can opt into this path.
        let policy = Policy::runtime();
        let send = dispatch(request, purpose, policy, |req| client.execute(req))?;
        Ok(send.await.map_err(reqwest::Error::without_url)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use serde_json::json;
    use std::io::Write;

    const ALLOW: Policy = Policy {
        allowed: true,
        offline: false,
    };

    fn request(value: Value) -> Request {
        reqwest::Client::new()
            .post("https://example.invalid/private/path?q=hidden-query")
            .header("x-api-key", "hidden-credential")
            .json(&value)
            .build()
            .unwrap()
    }

    fn package(value: Value) -> Value {
        let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        zip.write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
        json!({"payload_base64":base64::engine::general_purpose::STANDARD.encode(zip.finish().unwrap()),
               "consent_token":"hidden-consent", "payload_encoding":"gzip+json"})
    }

    #[test]
    fn secret_prefixes_require_a_boundary() {
        for safe in ["task-management", "disk-management", "task-capability"] {
            assert!(!sensitive(safe), "{safe}");
        }
        for sample in [
            "sk-synthetic_12345",
            "key: sk-proj-0123456789",
            "Bearer synthetic123",
            "ghp_0123456789abcdef",
        ] {
            assert!(sensitive(sample));
        }
    }

    #[test]
    fn embedding_and_cli_policy_matrix() {
        let offline = Policy {
            offline: true,
            ..ALLOW
        };
        for host in ["localhost:11434", "http://127.0.0.1:11434", "[::1]:11434"] {
            assert!(ollama_loopback(host));
        }
        for host in [
            "https://model.invalid",
            "localhost.example:11434",
            "bad host",
        ] {
            assert!(!ollama_loopback(host));
        }
        assert_eq!(offline.check(false, false), Err(EgressError::Offline));
        assert_eq!(offline.check(true, false), Ok(()));
        assert_eq!(
            Policy::default().check(true, false),
            Err(EgressError::Denied)
        );
        for (policy, input, reason) in [
            (offline, "hello", EgressError::Offline),
            (Policy::default(), "hello", EgressError::Denied),
            (ALLOW, "api_key=synthetic123", EgressError::Sensitive),
        ] {
            let req = request(json!({"input":input,"model":"bge-m3"}));
            let err = dispatch(req, Purpose::Embedding, policy, |_| {
                panic!("unexpected send")
            })
            .unwrap_err();
            assert_eq!(err.downcast_ref::<EgressError>(), Some(&reason));
        }
    }

    #[test]
    fn simulated_transport_receives_previewed_fields_and_bytes() {
        for (purpose, body) in [
            (
                Purpose::Discovery,
                json!({"query":"hidden-value","tool_id":"docdex"}),
            ),
            (Purpose::AnswerCache, json!({"context":"hidden-value"})),
            (
                Purpose::Embedding,
                json!({"input":"hidden-value","model":"bge-m3"}),
            ),
            (Purpose::Registration, json!({"client_id":"hidden-value"})),
            (
                Purpose::Inference,
                json!({"messages":[{"content":"hidden-value"}],"model":"example"}),
            ),
            (
                Purpose::Telemetry,
                package(json!({"events":[{"query":"hidden-value"}]})),
            ),
        ] {
            let req = request(body);
            let plan = preview_with_policy(&req, purpose, ALLOW).unwrap();
            let rendered = serde_json::to_string(&plan).unwrap();
            assert!(!rendered.contains("hidden-") && !rendered.contains("private/path"));
            let observed = dispatch(req, purpose, ALLOW, |sent| {
                let bytes = sent.body().unwrap().as_bytes().unwrap();
                assert_eq!(plan.body_bytes, bytes.len());
                assert_eq!(plan.query_bytes, sent.url().query().unwrap().len());
                assert_eq!(plan.destination, "https://example.invalid");
                let json: Value = serde_json::from_slice(bytes).unwrap();
                let mut fields: Vec<_> = json
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|k| format!("body.{k}=[masked]"))
                    .collect();
                fields.extend(
                    sent.headers()
                        .keys()
                        .map(|k| format!("header.{k}=[masked]")),
                );
                fields.extend(
                    sent.url()
                        .query_pairs()
                        .map(|(k, _)| format!("query.{k}=[masked]")),
                );
                fields.sort();
                fields
            })
            .unwrap();
            assert_eq!(plan.fields, observed);
        }
    }

    #[test]
    fn blocked_requests_never_reach_transport() {
        let mut sends = 0;
        for (purpose, policy, body) in [
            (Purpose::Discovery, Policy::default(), json!({"query":"ok"})),
            (Purpose::Unclassified, ALLOW, json!({})),
            (
                Purpose::Inference,
                Policy {
                    offline: true,
                    ..ALLOW
                },
                json!({"prompt":"ok"}),
            ),
            (
                Purpose::Inference,
                ALLOW,
                json!({"messages":[{"content":"api_key=synthetic123"}]}),
            ),
            (
                Purpose::Discovery,
                ALLOW,
                json!({"query":"Bearer synthetic123"}),
            ),
            (
                Purpose::Telemetry,
                ALLOW,
                package(json!({"events":[{"password":"synthetic"}]})),
            ),
            (
                Purpose::Telemetry,
                ALLOW,
                json!({"payload_base64":"broken"}),
            ),
        ] {
            let err = dispatch(request(body), purpose, policy, |_| sends += 1).unwrap_err();
            assert!(!err.to_string().contains("synthetic"));
        }
        let mut req = request(json!({}));
        req.url_mut()
            .set_query(Some("query=password%3Dsynthetic123"));
        assert!(dispatch(req, Purpose::AnswerCache, ALLOW, |_| sends += 1).is_err());
        assert_eq!(sends, 0);
    }
}
