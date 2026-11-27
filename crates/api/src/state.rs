use relayforge_storage::JobRepository;
use relayforge_storage::OperationsRepository;
use relayforge_storage::SecurityRepository;
use relayforge_storage::WebhookRepository;
use relayforge_webhook::SecretCipher;

#[derive(Clone)]
pub struct AppState {
    pub jobs: JobRepository,
    pub webhooks: WebhookRepository,
    pub webhook_cipher: SecretCipher,
    pub allow_private_webhooks: bool,
    pub security: SecurityRepository,
    pub secure_cookies: bool,
    pub operations: OperationsRepository,
    pub registration_enabled: bool,
}
