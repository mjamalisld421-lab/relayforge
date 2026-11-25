use relayforge_storage::JobRepository;
use relayforge_storage::WebhookRepository;
use relayforge_webhook::SecretCipher;

#[derive(Clone)]
pub struct AppState {
    pub jobs: JobRepository,
    pub webhooks: WebhookRepository,
    pub webhook_cipher: SecretCipher,
    pub allow_private_webhooks: bool,
}
