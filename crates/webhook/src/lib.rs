use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use hmac::{Hmac, Mac};
use rand::RngCore;
use reqwest::{Client, StatusCode, redirect::Policy};
use sha2::Sha256;
use thiserror::Error;
use tokio::net::lookup_host;
use url::{Host, Url};
use uuid::Uuid;

const SECRET_AAD: &[u8] = b"relayforge-webhook-secret-v1";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error)]
pub enum WebhookError {
    #[error("WEBHOOK_MASTER_KEY must be exactly 64 hexadecimal characters")]
    InvalidMasterKey,
    #[error("webhook secret encryption failed")]
    Encryption,
    #[error("webhook secret decryption failed")]
    Decryption,
    #[error("invalid webhook destination: {0}")]
    InvalidDestination(String),
    #[error("webhook DNS resolution failed: {0}")]
    Dns(String),
    #[error("webhook HTTP client configuration failed: {0}")]
    Client(String),
}

#[derive(Clone)]
pub struct SecretCipher {
    cipher: Aes256Gcm,
}

impl SecretCipher {
    pub fn from_hex(value: &str) -> Result<Self, WebhookError> {
        let bytes = hex::decode(value).map_err(|_| WebhookError::InvalidMasterKey)?;
        if bytes.len() != 32 {
            return Err(WebhookError::InvalidMasterKey);
        }
        Ok(Self {
            cipher: Aes256Gcm::new_from_slice(&bytes)
                .map_err(|_| WebhookError::InvalidMasterKey)?,
        })
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<EncryptedSecret, WebhookError> {
        let mut nonce = [0_u8; 12];
        rand::rng().fill_bytes(&mut nonce);
        let ciphertext = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: SECRET_AAD,
                },
            )
            .map_err(|_| WebhookError::Encryption)?;
        Ok(EncryptedSecret {
            ciphertext,
            nonce: nonce.to_vec(),
        })
    }

    pub fn decrypt(&self, encrypted: &EncryptedSecret) -> Result<Vec<u8>, WebhookError> {
        if encrypted.nonce.len() != 12 {
            return Err(WebhookError::Decryption);
        }
        self.cipher
            .decrypt(
                Nonce::from_slice(&encrypted.nonce),
                Payload {
                    msg: &encrypted.ciphertext,
                    aad: SECRET_AAD,
                },
            )
            .map_err(|_| WebhookError::Decryption)
    }
}

#[derive(Debug, Clone)]
pub struct EncryptedSecret {
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
}

#[must_use]
pub fn generate_signing_secret() -> String {
    let mut bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("whsec_{}", hex::encode(bytes))
}

#[must_use]
pub fn sign(secret: &[u8], timestamp: i64, body: &[u8]) -> String {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("v1={}", hex::encode(mac.finalize().into_bytes()))
}

#[must_use]
pub fn verify_signature(secret: &[u8], timestamp: i64, body: &[u8], signature: &str) -> bool {
    let Some(encoded) = signature.strip_prefix("v1=") else {
        return false;
    };
    let Ok(expected) = hex::decode(encoded) else {
        return false;
    };
    let mut mac = <HmacSha256 as Mac>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    mac.verify_slice(&expected).is_ok()
}

#[derive(Debug, Clone)]
pub struct DeliveryRequest<'a> {
    pub url: &'a str,
    pub body: &'a [u8],
    pub secret: &'a [u8],
    pub timestamp: i64,
    pub event_id: &'a str,
    pub delivery_id: Uuid,
    pub allow_private_destinations: bool,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryOutcome {
    pub success: bool,
    pub retryable: bool,
    pub status_code: Option<u16>,
    pub response_body: Option<String>,
    pub error_message: Option<String>,
    pub retry_after_seconds: Option<u64>,
}

pub async fn deliver(request: DeliveryRequest<'_>) -> Result<DeliveryOutcome, WebhookError> {
    let destination = validate_destination(request.url, request.allow_private_destinations).await?;
    let client = pinned_client(&destination, request.timeout)?;
    let signature = sign(request.secret, request.timestamp, request.body);
    let response = client
        .post(destination.url)
        .header("content-type", "application/json")
        .header("user-agent", "RelayForge-Webhooks/0.1")
        .header("x-relayforge-event-id", request.event_id)
        .header("x-relayforge-delivery-id", request.delivery_id.to_string())
        .header("x-relayforge-timestamp", request.timestamp.to_string())
        .header("x-relayforge-signature", signature)
        .header("idempotency-key", request.delivery_id.to_string())
        .body(request.body.to_vec())
        .send()
        .await;

    let mut response = match response {
        Ok(response) => response,
        Err(error) => {
            return Ok(DeliveryOutcome {
                success: false,
                retryable: error.is_timeout() || error.is_connect() || error.is_request(),
                status_code: None,
                response_body: None,
                error_message: Some(error.to_string()),
                retry_after_seconds: None,
            });
        }
    };
    let status = response.status();
    let retry_after_seconds = if status == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .map(|seconds| seconds.min(3600))
    } else {
        None
    };
    let mut response_bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| WebhookError::Client(error.to_string()))?
    {
        let remaining = MAX_RESPONSE_BYTES.saturating_sub(response_bytes.len());
        response_bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if response_bytes.len() >= MAX_RESPONSE_BYTES {
            break;
        }
    }
    let response_body =
        (!response_bytes.is_empty()).then(|| String::from_utf8_lossy(&response_bytes).into_owned());
    let success = status.is_success();
    let retryable = status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
        || status.as_u16() == 425
        || status.is_server_error();
    Ok(DeliveryOutcome {
        success,
        retryable: !success && retryable,
        status_code: Some(status.as_u16()),
        response_body,
        error_message: (!success).then(|| format!("webhook returned HTTP {}", status.as_u16())),
        retry_after_seconds,
    })
}

pub async fn validate_url(value: &str, allow_private: bool) -> Result<(), WebhookError> {
    validate_destination(value, allow_private).await.map(|_| ())
}

struct ValidatedDestination {
    url: Url,
    host: String,
    addresses: Vec<SocketAddr>,
}

async fn validate_destination(
    value: &str,
    allow_private: bool,
) -> Result<ValidatedDestination, WebhookError> {
    let url =
        Url::parse(value).map_err(|error| WebhookError::InvalidDestination(error.to_string()))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(WebhookError::InvalidDestination(
            "embedded credentials are forbidden".to_owned(),
        ));
    }
    if allow_private {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(WebhookError::InvalidDestination(
                "only HTTP(S) is supported".to_owned(),
            ));
        }
    } else if url.scheme() != "https" {
        return Err(WebhookError::InvalidDestination(
            "production destinations must use HTTPS".to_owned(),
        ));
    }
    let host = url
        .host()
        .ok_or_else(|| WebhookError::InvalidDestination("host is required".to_owned()))?;
    let host_string = host.to_string();
    let port = url
        .port_or_known_default()
        .ok_or_else(|| WebhookError::InvalidDestination("port is required".to_owned()))?;
    if !allow_private && port != 443 {
        return Err(WebhookError::InvalidDestination(
            "production destinations must use port 443".to_owned(),
        ));
    }
    let addresses = match host {
        Host::Ipv4(address) => vec![SocketAddr::new(IpAddr::V4(address), port)],
        Host::Ipv6(address) => vec![SocketAddr::new(IpAddr::V6(address), port)],
        Host::Domain(domain) => lookup_host((domain, port))
            .await
            .map_err(|error| WebhookError::Dns(error.to_string()))?
            .collect::<Vec<_>>(),
    };
    if addresses.is_empty() {
        return Err(WebhookError::Dns(
            "destination resolved to no addresses".to_owned(),
        ));
    }
    if !allow_private && addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err(WebhookError::InvalidDestination(
            "destination resolves to a non-public network address".to_owned(),
        ));
    }
    Ok(ValidatedDestination {
        url,
        host: host_string,
        addresses,
    })
}

fn pinned_client(
    destination: &ValidatedDestination,
    timeout: Duration,
) -> Result<Client, WebhookError> {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5).min(timeout))
        .timeout(timeout)
        .resolve_to_addrs(&destination.host, &destination.addresses)
        .build()
        .map_err(|error| WebhookError::Client(error.to_string()))
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_ipv4(ip),
        IpAddr::V6(ip) => is_public_ipv6(ip),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || ip.is_unspecified()
        || a == 0
        || (a == 100 && (64..=127).contains(&b))
        || (a == 198 && (18..=19).contains(&b))
        || (a == 192 && b == 0))
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xffc0) == 0xfec0
        || (segments[0] == 0x2001 && segments[1] == 0x0db8))
}

#[cfg(test)]
mod tests {
    use super::{
        DeliveryRequest, SecretCipher, deliver, generate_signing_secret, sign,
        validate_destination, verify_signature,
    };
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use uuid::Uuid;

    async fn receiver(response: &'static str) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind receiver");
        let address = listener.local_addr().expect("receiver address");
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept request");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let read = stream.read(&mut buffer).await.expect("read request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let Some(header_end) = request.windows(4).position(|part| part == b"\r\n\r\n")
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
            stream
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            request
        });
        (format!("http://{address}/webhooks"), task)
    }

    #[test]
    fn encrypted_secrets_round_trip_and_use_random_nonces() {
        let cipher = SecretCipher::from_hex(&"11".repeat(32)).expect("key");
        let first = cipher.encrypt(b"whsec_example").expect("encrypt");
        let second = cipher.encrypt(b"whsec_example").expect("encrypt");
        assert_ne!(first.nonce, second.nonce);
        assert_eq!(cipher.decrypt(&first).expect("decrypt"), b"whsec_example");
    }

    #[test]
    fn signatures_verify_exact_transmitted_bytes() {
        let signature = sign(b"secret", 1_700_000_000, br#"{"ok":true}"#);
        assert!(verify_signature(
            b"secret",
            1_700_000_000,
            br#"{"ok":true}"#,
            &signature
        ));
        assert!(!verify_signature(
            b"secret",
            1_700_000_001,
            br#"{"ok":true}"#,
            &signature
        ));
    }

    #[test]
    fn generated_signing_secret_has_expected_entropy_encoding() {
        let secret = generate_signing_secret();
        assert!(secret.starts_with("whsec_"));
        assert_eq!(secret.len(), 70);
    }

    #[tokio::test]
    async fn production_rejects_private_and_insecure_destinations() {
        assert!(
            validate_destination("http://example.com/hook", false)
                .await
                .is_err()
        );
        assert!(
            validate_destination("https://127.0.0.1/hook", false)
                .await
                .is_err()
        );
        assert!(
            validate_destination("https://169.254.169.254/latest", false)
                .await
                .is_err()
        );
        assert!(
            validate_destination("https://[::1]/hook", false)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn delivery_sends_exact_body_and_classifies_responses() {
        let (url, received) =
            receiver("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let body = br#"{"event":"paid"}"#;
        let outcome = deliver(DeliveryRequest {
            url: &url,
            body,
            secret: b"receiver-secret",
            timestamp: 1_700_000_000,
            event_id: "evt_1",
            delivery_id: Uuid::nil(),
            allow_private_destinations: true,
            timeout: Duration::from_secs(2),
        })
        .await
        .expect("delivery");
        assert!(outcome.success);
        let request = received.await.expect("receiver task");
        let request_text = String::from_utf8_lossy(&request).to_ascii_lowercase();
        assert!(request.ends_with(body));
        assert!(request_text.contains("x-relayforge-signature: v1="));
        assert!(request_text.contains("x-relayforge-event-id: evt_1"));

        let (url, _) = receiver(
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 17\r\nContent-Length: 4\r\nConnection: close\r\n\r\nwait",
        ).await;
        let outcome = deliver(DeliveryRequest {
            url: &url,
            body: b"{}",
            secret: b"secret",
            timestamp: 1,
            event_id: "evt_2",
            delivery_id: Uuid::nil(),
            allow_private_destinations: true,
            timeout: Duration::from_secs(2),
        })
        .await
        .expect("delivery");
        assert!(!outcome.success);
        assert!(outcome.retryable);
        assert_eq!(outcome.status_code, Some(429));
        assert_eq!(outcome.retry_after_seconds, Some(17));

        let (url, _) = receiver(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\nConnection: close\r\n\r\nerror",
        )
        .await;
        let outcome = deliver(DeliveryRequest {
            url: &url,
            body: b"{}",
            secret: b"secret",
            timestamp: 1,
            event_id: "evt_3",
            delivery_id: Uuid::nil(),
            allow_private_destinations: true,
            timeout: Duration::from_secs(2),
        })
        .await
        .expect("delivery");
        assert!(!outcome.success);
        assert!(outcome.retryable);
        assert_eq!(outcome.status_code, Some(500));
    }

    #[tokio::test]
    async fn delivery_classifies_timeout_and_connection_refusal_as_retryable() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind delayed receiver");
        let address = listener.local_addr().expect("receiver address");
        let delayed = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.expect("accept request");
            tokio::time::sleep(Duration::from_millis(250)).await;
        });
        let url = format!("http://{address}/webhooks");
        let outcome = deliver(DeliveryRequest {
            url: &url,
            body: b"{}",
            secret: b"secret",
            timestamp: 1,
            event_id: "evt_timeout",
            delivery_id: Uuid::nil(),
            allow_private_destinations: true,
            timeout: Duration::from_millis(50),
        })
        .await
        .expect("timeout should be classified");
        assert!(!outcome.success);
        assert!(outcome.retryable);
        assert!(outcome.error_message.is_some());
        delayed.await.expect("delayed receiver task");

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("reserve refused address");
        let address = listener.local_addr().expect("refused address");
        drop(listener);
        let url = format!("http://{address}/webhooks");
        let outcome = deliver(DeliveryRequest {
            url: &url,
            body: b"{}",
            secret: b"secret",
            timestamp: 1,
            event_id: "evt_refused",
            delivery_id: Uuid::nil(),
            allow_private_destinations: true,
            timeout: Duration::from_millis(250),
        })
        .await
        .expect("refusal should be classified");
        assert!(!outcome.success);
        assert!(outcome.retryable);
        assert!(outcome.error_message.is_some());
    }
}
