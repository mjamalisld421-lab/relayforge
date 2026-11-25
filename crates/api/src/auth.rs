use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use relayforge_storage::{
    ApiKeySummary, NewApiKey, SecurityIdentity, Workspace, WorkspaceMember, WorkspaceRole,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

const SESSION_COOKIE: &str = "relayforge_session";
const SESSION_HOURS: i64 = 12;
const REQUESTS_PER_MINUTE: i32 = 120;
const ALLOWED_SCOPES: &[&str] = &[
    "jobs:read",
    "jobs:write",
    "webhooks:read",
    "webhooks:write",
    "events:publish",
];

#[derive(Clone)]
pub struct AuthContext {
    pub identity: SecurityIdentity,
    pub kind: AuthKind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    Session,
    ApiKey,
}

impl AuthContext {
    pub fn require_read(&self, scope: &str) -> Result<(), ApiError> {
        if self.kind == AuthKind::Session || self.identity.scopes.iter().any(|item| item == scope) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }
    pub fn require_write(&self, scope: &str) -> Result<(), ApiError> {
        if !self.identity.role.can_write() {
            return Err(ApiError::Forbidden);
        }
        self.require_read(scope)
    }
    pub fn require_admin(&self) -> Result<Uuid, ApiError> {
        if self.kind != AuthKind::Session || !self.identity.role.can_administer() {
            return Err(ApiError::Forbidden);
        }
        self.identity.user_id.ok_or(ApiError::Forbidden)
    }
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}
#[derive(Serialize)]
pub struct LoginResponse {
    pub csrf_token: String,
    pub expires_at: DateTime<Utc>,
    pub user: UserResponse,
    pub workspaces: Vec<Workspace>,
}
#[derive(Serialize)]
pub struct UserResponse {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let credential = state
        .security
        .credential_by_email(request.email.trim())
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let parsed =
        PasswordHash::new(&credential.password_hash).map_err(|_| ApiError::Unauthorized)?;
    Argon2::default()
        .verify_password(request.password.as_bytes(), &parsed)
        .map_err(|_| ApiError::Unauthorized)?;
    let session_token = random_token(32);
    let csrf_token = random_token(32);
    let expires_at = state
        .security
        .create_session(
            credential.id,
            &hash(&session_token),
            &hash(&csrf_token),
            Duration::hours(SESSION_HOURS),
        )
        .await?;
    let workspaces = state.security.workspaces_for_user(credential.id).await?;
    let mut response = Json(LoginResponse {
        csrf_token,
        expires_at,
        user: UserResponse {
            id: credential.id,
            email: credential.email,
            display_name: credential.display_name,
        },
        workspaces,
    })
    .into_response();
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE}={session_token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        SESSION_HOURS * 3600,
        secure
    );
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|_| ApiError::Internal)?,
    );
    Ok(response)
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(token) = cookie_value(&headers, SESSION_COOKIE) {
        state.security.revoke_session(&hash(token)).await?;
    }
    let mut response = axum::http::StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "relayforge_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        ),
    );
    Ok(response)
}

pub async fn me(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
) -> Result<Json<Vec<Workspace>>, ApiError> {
    let user_id = auth.identity.user_id.ok_or(ApiError::Forbidden)?;
    Ok(Json(state.security.workspaces_for_user(user_id).await?))
}

#[derive(Deserialize)]
pub struct CreateWorkspaceRequest {
    pub name: String,
    pub slug: String,
}
pub async fn create_workspace(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    Json(request): Json<CreateWorkspaceRequest>,
) -> Result<(axum::http::StatusCode, Json<Workspace>), ApiError> {
    let user_id = auth.identity.user_id.ok_or(ApiError::Forbidden)?;
    let name = request.name.trim();
    let slug = request.slug.trim();
    if name.is_empty()
        || name.len() > 100
        || slug.len() < 3
        || slug.len() > 64
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ApiError::Validation(
            "invalid workspace name or slug".to_owned(),
        ));
    }
    let workspace = state.security.create_workspace(user_id, name, slug).await?;
    let identity = SecurityIdentity {
        workspace_id: workspace.id,
        ..auth.identity.clone()
    };
    state
        .security
        .audit(
            &identity,
            "workspace.create",
            "workspace",
            Some(&workspace.id.to_string()),
            serde_json::json!({"name":name}),
        )
        .await?;
    Ok((axum::http::StatusCode::CREATED, Json(workspace)))
}

#[derive(Deserialize)]
pub struct InviteMemberRequest {
    pub email: String,
    pub display_name: String,
    pub password: String,
    pub role: WorkspaceRole,
}
pub async fn invite_member(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    Json(request): Json<InviteMemberRequest>,
) -> Result<(axum::http::StatusCode, Json<WorkspaceMember>), ApiError> {
    auth.require_admin()?;
    if request.role == WorkspaceRole::Owner && auth.identity.role != WorkspaceRole::Owner {
        return Err(ApiError::Forbidden);
    }
    if !request.email.contains('@') || request.display_name.trim().is_empty() {
        return Err(ApiError::Validation(
            "valid email and display name are required".to_owned(),
        ));
    }
    let password_hash = hash_password(&request.password)
        .map_err(|error| ApiError::Validation(error.to_string()))?;
    let member = state
        .security
        .add_member(
            auth.identity.workspace_id,
            request.email.trim(),
            request.display_name.trim(),
            &password_hash,
            request.role,
        )
        .await?;
    state
        .security
        .audit(
            &auth.identity,
            "workspace.member_invite",
            "workspace_member",
            Some(&member.user_id.to_string()),
            serde_json::json!({"role":member.role.as_str()}),
        )
        .await?;
    Ok((axum::http::StatusCode::CREATED, Json(member)))
}
pub async fn list_members(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
) -> Result<Json<Vec<WorkspaceMember>>, ApiError> {
    auth.require_admin()?;
    Ok(Json(
        state
            .security
            .list_members(auth.identity.workspace_id)
            .await?,
    ))
}
#[derive(Deserialize)]
pub struct ChangeRoleRequest {
    pub role: WorkspaceRole,
}
pub async fn change_member_role(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    axum::extract::Path(user_id): axum::extract::Path<Uuid>,
    Json(request): Json<ChangeRoleRequest>,
) -> Result<Json<WorkspaceMember>, ApiError> {
    auth.require_admin()?;
    let members = state
        .security
        .list_members(auth.identity.workspace_id)
        .await?;
    let current = members
        .iter()
        .find(|member| member.user_id == user_id)
        .ok_or(ApiError::NotFound)?;
    if auth.identity.role != WorkspaceRole::Owner
        && (current.role == WorkspaceRole::Owner || request.role == WorkspaceRole::Owner)
    {
        return Err(ApiError::Forbidden);
    }
    state
        .security
        .change_member_role(auth.identity.workspace_id, user_id, request.role)
        .await?;
    state
        .security
        .audit(
            &auth.identity,
            "workspace.member_role_change",
            "workspace_member",
            Some(&user_id.to_string()),
            serde_json::json!({"from":current.role.as_str(),"to":request.role.as_str()}),
        )
        .await?;
    let member = state
        .security
        .list_members(auth.identity.workspace_id)
        .await?
        .into_iter()
        .find(|member| member.user_id == user_id)
        .ok_or(ApiError::NotFound)?;
    Ok(Json(member))
}
pub async fn remove_member(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    axum::extract::Path(user_id): axum::extract::Path<Uuid>,
) -> Result<axum::http::StatusCode, ApiError> {
    auth.require_admin()?;
    let target = state
        .security
        .list_members(auth.identity.workspace_id)
        .await?
        .into_iter()
        .find(|member| member.user_id == user_id)
        .ok_or(ApiError::NotFound)?;
    if auth.identity.role != WorkspaceRole::Owner && target.role == WorkspaceRole::Owner {
        return Err(ApiError::Forbidden);
    }
    state
        .security
        .remove_member(auth.identity.workspace_id, user_id)
        .await?;
    state
        .security
        .audit(
            &auth.identity,
            "workspace.member_remove",
            "workspace_member",
            Some(&user_id.to_string()),
            serde_json::json!({}),
        )
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct CreateKeyRequest {
    pub name: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
}
#[derive(Serialize)]
pub struct CreatedKeyResponse {
    pub key: String,
    pub api_key: ApiKeySummary,
}

pub async fn create_api_key(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    Json(request): Json<CreateKeyRequest>,
) -> Result<(axum::http::StatusCode, Json<CreatedKeyResponse>), ApiError> {
    let user_id = auth.require_admin()?;
    if request.name.trim().is_empty()
        || request.name.len() > 100
        || request.scopes.is_empty()
        || request.scopes.len() > 20
        || request
            .scopes
            .iter()
            .any(|scope| !ALLOWED_SCOPES.contains(&scope.as_str()))
    {
        return Err(ApiError::Validation(
            "invalid API key name or scopes".to_owned(),
        ));
    }
    if request.expires_at.is_some_and(|at| at <= Utc::now()) {
        return Err(ApiError::Validation(
            "API key expiration must be in the future".to_owned(),
        ));
    }
    let prefix = format!("rfk_{}", &random_token(6)[..12]);
    let secret = random_token(32);
    let key = format!("{prefix}_{secret}");
    let api_key = state
        .security
        .create_api_key(NewApiKey {
            workspace_id: auth.identity.workspace_id,
            user_id,
            name: request.name.trim(),
            prefix: &prefix,
            hash: &hash(&key),
            scopes: &request.scopes,
            expires_at: request.expires_at,
        })
        .await?;
    state
        .security
        .audit(
            &auth.identity,
            "api_key.create",
            "api_key",
            Some(&api_key.id.to_string()),
            serde_json::json!({"prefix": prefix, "scopes": request.scopes}),
        )
        .await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(CreatedKeyResponse { key, api_key }),
    ))
}

pub async fn list_api_keys(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
) -> Result<Json<Vec<ApiKeySummary>>, ApiError> {
    auth.require_admin()?;
    Ok(Json(
        state
            .security
            .list_api_keys(auth.identity.workspace_id)
            .await?,
    ))
}
pub async fn revoke_api_key(
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<axum::http::StatusCode, ApiError> {
    auth.require_admin()?;
    if !state
        .security
        .revoke_api_key(auth.identity.workspace_id, id)
        .await?
    {
        return Err(ApiError::NotFound);
    }
    state
        .security
        .audit(
            &auth.identity,
            "api_key.revoke",
            "api_key",
            Some(&id.to_string()),
            serde_json::json!({}),
        )
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn require_auth(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Result<Response, ApiError> {
    let workspace = request
        .headers()
        .get("x-workspace-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    let (identity, kind, subject) = if let Some(value) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    {
        let identity = state
            .security
            .api_key_identity(&hash(value))
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let subject = identity
            .api_key_id
            .expect("API key identity has id")
            .to_string();
        (identity, AuthKind::ApiKey, subject)
    } else {
        let token =
            cookie_value(request.headers(), SESSION_COOKIE).ok_or(ApiError::Unauthorized)?;
        let mutating = !matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        );
        let csrf = if mutating {
            Some(
                request
                    .headers()
                    .get("x-csrf-token")
                    .and_then(|value| value.to_str().ok())
                    .ok_or(ApiError::Forbidden)?,
            )
        } else {
            None
        };
        let identity = state
            .security
            .session_identity(&hash(token), csrf.map(hash).as_deref(), workspace)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let subject = identity
            .user_id
            .expect("session identity has user")
            .to_string();
        (identity, AuthKind::Session, subject)
    };
    let subject_type = if kind == AuthKind::ApiKey {
        "api_key"
    } else {
        "user"
    };
    if !state
        .security
        .consume_rate_limit(subject_type, &subject, REQUESTS_PER_MINUTE)
        .await?
    {
        return Err(ApiError::RateLimited);
    }
    request
        .extensions_mut()
        .insert(AuthContext { identity, kind });
    Ok(next.run(request).await)
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    if password.len() < 12 {
        anyhow::bail!("bootstrap password must contain at least 12 characters");
    }
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
        .map_err(|error| anyhow::anyhow!("password hashing failed: {error}"))?
        .to_string())
}
fn hash(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}
fn random_token(bytes: usize) -> String {
    let mut value = vec![0_u8; bytes];
    rand::rng().fill_bytes(&mut value);
    hex::encode(value)
}
fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .map(str::trim)
        .find_map(|part| {
            let (key, value) = part.split_once('=')?;
            (key == name).then_some(value)
        })
}

#[cfg(test)]
mod tests {
    use super::{AuthContext, AuthKind, hash_password};
    use relayforge_storage::{SecurityIdentity, WorkspaceRole};
    use uuid::Uuid;
    #[test]
    fn role_and_scope_checks_are_server_side() {
        let viewer = AuthContext {
            identity: SecurityIdentity {
                user_id: Some(Uuid::nil()),
                api_key_id: None,
                workspace_id: Uuid::nil(),
                role: WorkspaceRole::Viewer,
                scopes: vec![],
            },
            kind: AuthKind::Session,
        };
        assert!(viewer.require_read("jobs:read").is_ok());
        assert!(viewer.require_write("jobs:write").is_err());
    }
    #[test]
    fn password_hash_is_not_plaintext() {
        let hash = hash_password("a sufficiently long password").expect("hash");
        assert!(!hash.contains("sufficiently long"));
        assert!(hash.starts_with("$argon2"));
    }
}
