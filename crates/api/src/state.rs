use relayforge_storage::JobRepository;

#[derive(Clone)]
pub struct AppState {
    pub jobs: JobRepository,
}
