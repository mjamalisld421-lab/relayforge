use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkspaceRole {
    Owner,
    Admin,
    Developer,
    Viewer,
}

impl WorkspaceRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "OWNER",
            Self::Admin => "ADMIN",
            Self::Developer => "DEVELOPER",
            Self::Viewer => "VIEWER",
        }
    }
    pub const fn can_write(self) -> bool {
        matches!(self, Self::Owner | Self::Admin | Self::Developer)
    }
    pub const fn can_administer(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub role: WorkspaceRole,
}
#[derive(Debug, Clone)]
pub struct UserCredential {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub password_hash: String,
}
#[derive(Debug, Clone)]
pub struct RegisteredAccount {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub workspace: Workspace,
    pub expires_at: DateTime<Utc>,
}
#[derive(Debug, Clone)]
pub struct SecurityIdentity {
    pub user_id: Option<Uuid>,
    pub api_key_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub role: WorkspaceRole,
    pub scopes: Vec<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ApiKeySummary {
    pub id: Uuid,
    pub name: String,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceMember {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: WorkspaceRole,
    pub created_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize)]
pub struct UserProfile {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub email_verified: bool,
    pub created_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SessionSummary {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub current: bool,
}

pub struct NewApiKey<'a> {
    pub workspace_id: Uuid,
    pub user_id: Uuid,
    pub name: &'a str,
    pub prefix: &'a str,
    pub hash: &'a [u8],
    pub scopes: &'a [String],
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Clone)]
pub struct SecurityRepository {
    pool: PgPool,
}

impl SecurityRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn bootstrap_owner(
        &self,
        email: &str,
        display_name: &str,
        password_hash: &str,
        workspace_name: &str,
        workspace_slug: &str,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let existing: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users)")
            .fetch_one(&mut *tx)
            .await?;
        if existing {
            tx.rollback().await?;
            return Ok(false);
        }
        let user_id = Uuid::now_v7();
        let workspace_id = Uuid::now_v7();
        sqlx::query("INSERT INTO users (id,email,password_hash,display_name) VALUES ($1,$2,$3,$4)")
            .bind(user_id)
            .bind(email)
            .bind(password_hash)
            .bind(display_name)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO workspaces (id,name,slug) VALUES ($1,$2,$3)")
            .bind(workspace_id)
            .bind(workspace_name)
            .bind(workspace_slug)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO workspace_memberships (workspace_id,user_id,role) VALUES ($1,$2,'OWNER')",
        )
        .bind(workspace_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO audit_logs (id,workspace_id,actor_user_id,action,resource_type,resource_id) VALUES ($1,$2,$3,'workspace.bootstrap','workspace',$4)").bind(Uuid::now_v7()).bind(workspace_id).bind(user_id).bind(workspace_id.to_string()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn credential_by_email(
        &self,
        email: &str,
    ) -> Result<Option<UserCredential>, StorageError> {
        Ok(sqlx::query_as::<_, CredentialRow>("SELECT id,email,display_name,password_hash FROM users WHERE lower(email)=lower($1) AND disabled_at IS NULL").bind(email).fetch_optional(&self.pool).await?.map(Into::into))
    }
    pub async fn profile(&self, user_id: Uuid) -> Result<Option<UserProfile>, StorageError> {
        Ok(sqlx::query_as::<_, UserProfileRow>("SELECT id,email,display_name,email_verified_at IS NOT NULL AS email_verified,created_at FROM users WHERE id=$1 AND disabled_at IS NULL")
            .bind(user_id).fetch_optional(&self.pool).await?.map(Into::into))
    }
    pub async fn update_profile(
        &self,
        user_id: Uuid,
        display_name: &str,
    ) -> Result<Option<UserProfile>, StorageError> {
        Ok(sqlx::query_as::<_, UserProfileRow>("UPDATE users SET display_name=$2 WHERE id=$1 AND disabled_at IS NULL RETURNING id,email,display_name,email_verified_at IS NOT NULL AS email_verified,created_at")
            .bind(user_id).bind(display_name).fetch_optional(&self.pool).await?.map(Into::into))
    }
    pub async fn update_password_and_revoke_sessions(
        &self,
        user_id: Uuid,
        password_hash: &str,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE users SET password_hash=$2 WHERE id=$1 AND disabled_at IS NULL")
            .bind(user_id)
            .bind(password_hash)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE sessions SET revoked_at=CURRENT_TIMESTAMP WHERE user_id=$1 AND revoked_at IS NULL")
            .bind(user_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn list_sessions(
        &self,
        user_id: Uuid,
        current_hash: &[u8],
    ) -> Result<Vec<SessionSummary>, StorageError> {
        Ok(sqlx::query_as::<_, SessionSummary>("SELECT id,created_at,last_seen_at,expires_at,token_hash=$2 AS current FROM sessions WHERE user_id=$1 AND revoked_at IS NULL AND expires_at>CURRENT_TIMESTAMP ORDER BY created_at DESC")
            .bind(user_id).bind(current_hash).fetch_all(&self.pool).await?)
    }
    pub async fn revoke_other_sessions(
        &self,
        user_id: Uuid,
        current_hash: &[u8],
    ) -> Result<u64, StorageError> {
        Ok(sqlx::query("UPDATE sessions SET revoked_at=CURRENT_TIMESTAMP WHERE user_id=$1 AND token_hash<>$2 AND revoked_at IS NULL")
            .bind(user_id).bind(current_hash).execute(&self.pool).await?.rows_affected())
    }
    pub async fn disable_account(&self, user_id: Uuid) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE users SET disabled_at=CURRENT_TIMESTAMP WHERE id=$1 AND disabled_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE sessions SET revoked_at=CURRENT_TIMESTAMP WHERE user_id=$1 AND revoked_at IS NULL")
            .bind(user_id).execute(&mut *tx).await?;
        sqlx::query("UPDATE workspaces w SET archived_at=CURRENT_TIMESTAMP WHERE archived_at IS NULL AND EXISTS(SELECT 1 FROM workspace_memberships m WHERE m.workspace_id=w.id AND m.user_id=$1 AND m.role='OWNER') AND NOT EXISTS(SELECT 1 FROM workspace_memberships other WHERE other.workspace_id=w.id AND other.user_id<>$1 AND other.role='OWNER')")
            .bind(user_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn register_account(
        &self,
        email: &str,
        display_name: &str,
        password_hash: &str,
        workspace_name: &str,
        workspace_slug: &str,
        session_hash: &[u8],
        csrf_hash: &[u8],
        lifetime: Duration,
    ) -> Result<RegisteredAccount, StorageError> {
        let mut tx = self.pool.begin().await?;
        let settings: (bool, i32, i32) = sqlx::query_as(
            "SELECT registration_enabled,maximum_users,registrations_per_hour FROM application_settings WHERE singleton=TRUE FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !settings.0 {
            return Err(StorageError::Conflict(
                "registration is currently unavailable",
            ));
        }
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&mut *tx)
            .await?;
        let recent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE registration_source='public' AND created_at>=CURRENT_TIMESTAMP-INTERVAL '1 hour'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if total >= i64::from(settings.1) || recent >= i64::from(settings.2) {
            return Err(StorageError::QuotaExceeded("registration capacity"));
        }
        let duplicate: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(email)=lower($1))")
                .bind(email)
                .fetch_one(&mut *tx)
                .await?;
        if duplicate {
            return Err(StorageError::Conflict(
                "registration could not be completed",
            ));
        }

        let user_id = Uuid::now_v7();
        let workspace_id = Uuid::now_v7();
        let expires_at = Utc::now() + lifetime;
        sqlx::query("INSERT INTO users(id,email,password_hash,display_name,registration_source,terms_accepted_at) VALUES($1,$2,$3,$4,'public',CURRENT_TIMESTAMP)")
            .bind(user_id).bind(email).bind(password_hash).bind(display_name)
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO workspaces(id,name,slug,job_limit_per_day,max_active_jobs,webhook_limit_per_day,replay_limit_per_day,onboarding_step,outbound_webhooks_enabled,public_signup) VALUES($1,$2,$3,25,5,10,3,2,FALSE,TRUE)")
            .bind(workspace_id).bind(workspace_name).bind(workspace_slug)
            .execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO workspace_memberships(workspace_id,user_id,role) VALUES($1,$2,'OWNER')",
        )
        .bind(workspace_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO sessions(id,user_id,token_hash,csrf_token_hash,expires_at) VALUES($1,$2,$3,$4,$5)")
            .bind(Uuid::now_v7()).bind(user_id).bind(session_hash).bind(csrf_hash).bind(expires_at)
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO audit_logs(id,workspace_id,actor_user_id,action,resource_type,resource_id,metadata) VALUES($1,$2,$3,'account.register','user',$4,$5)")
            .bind(Uuid::now_v7()).bind(workspace_id).bind(user_id).bind(user_id.to_string())
            .bind(serde_json::json!({"source":"public"})).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(RegisteredAccount {
            user_id,
            email: email.to_owned(),
            display_name: display_name.to_owned(),
            workspace: Workspace {
                id: workspace_id,
                name: workspace_name.to_owned(),
                slug: workspace_slug.to_owned(),
                role: WorkspaceRole::Owner,
            },
            expires_at,
        })
    }

    pub async fn outbound_webhooks_enabled(
        &self,
        workspace_id: Uuid,
    ) -> Result<bool, StorageError> {
        Ok(sqlx::query_scalar(
            "SELECT outbound_webhooks_enabled FROM workspaces WHERE id=$1 AND archived_at IS NULL",
        )
        .bind(workspace_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or(false))
    }
    pub async fn member_invites_enabled(&self, workspace_id: Uuid) -> Result<bool, StorageError> {
        Ok(!sqlx::query_scalar::<_, bool>(
            "SELECT public_signup FROM workspaces WHERE id=$1 AND archived_at IS NULL",
        )
        .bind(workspace_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or(true))
    }
    pub async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &[u8],
        csrf_hash: &[u8],
        lifetime: Duration,
    ) -> Result<DateTime<Utc>, StorageError> {
        let expires_at = Utc::now() + lifetime;
        sqlx::query("INSERT INTO sessions (id,user_id,token_hash,csrf_token_hash,expires_at) VALUES ($1,$2,$3,$4,$5)").bind(Uuid::now_v7()).bind(user_id).bind(token_hash).bind(csrf_hash).bind(expires_at).execute(&self.pool).await?;
        Ok(expires_at)
    }
    pub async fn revoke_session(&self, token_hash: &[u8]) -> Result<bool, StorageError> {
        Ok(sqlx::query("UPDATE sessions SET revoked_at=CURRENT_TIMESTAMP WHERE token_hash=$1 AND revoked_at IS NULL").bind(token_hash).execute(&self.pool).await?.rows_affected() == 1)
    }
    pub async fn session_identity(
        &self,
        token_hash: &[u8],
        csrf_hash: Option<&[u8]>,
        workspace: Option<Uuid>,
    ) -> Result<Option<SecurityIdentity>, StorageError> {
        let row = sqlx::query_as::<_, IdentityRow>(r#"SELECT s.user_id,NULL::uuid AS api_key_id,m.workspace_id,m.role::text AS role,ARRAY[]::text[] AS scopes FROM sessions s JOIN workspace_memberships m ON m.user_id=s.user_id JOIN workspaces w ON w.id=m.workspace_id WHERE s.token_hash=$1 AND ($2::bytea IS NULL OR s.csrf_token_hash=$2) AND s.revoked_at IS NULL AND s.expires_at>CURRENT_TIMESTAMP AND w.archived_at IS NULL AND ($3::uuid IS NULL OR m.workspace_id=$3) ORDER BY m.created_at LIMIT 1"#).bind(token_hash).bind(csrf_hash).bind(workspace).fetch_optional(&self.pool).await?;
        if row.is_some() {
            sqlx::query("UPDATE sessions SET last_seen_at=CURRENT_TIMESTAMP WHERE token_hash=$1")
                .bind(token_hash)
                .execute(&self.pool)
                .await?;
        }
        row.map(TryInto::try_into).transpose()
    }
    pub async fn api_key_identity(
        &self,
        key_hash: &[u8],
    ) -> Result<Option<SecurityIdentity>, StorageError> {
        let row = sqlx::query_as::<_, IdentityRow>(r#"SELECT NULL::uuid AS user_id,k.id AS api_key_id,k.workspace_id,'DEVELOPER' AS role,k.scopes FROM api_keys k JOIN workspaces w ON w.id=k.workspace_id WHERE k.key_hash=$1 AND k.revoked_at IS NULL AND (k.expires_at IS NULL OR k.expires_at>CURRENT_TIMESTAMP) AND w.archived_at IS NULL"#).bind(key_hash).fetch_optional(&self.pool).await?;
        if let Some(ref identity) = row {
            sqlx::query("UPDATE api_keys SET last_used_at=CURRENT_TIMESTAMP WHERE id=$1")
                .bind(identity.api_key_id)
                .execute(&self.pool)
                .await?;
        }
        row.map(TryInto::try_into).transpose()
    }
    pub async fn workspaces_for_user(&self, user_id: Uuid) -> Result<Vec<Workspace>, StorageError> {
        sqlx::query_as::<_, WorkspaceRow>("SELECT w.id,w.name,w.slug,m.role::text AS role FROM workspaces w JOIN workspace_memberships m ON m.workspace_id=w.id WHERE m.user_id=$1 AND w.archived_at IS NULL ORDER BY w.name").bind(user_id).fetch_all(&self.pool).await?.into_iter().map(TryInto::try_into).collect()
    }
    pub async fn create_workspace(
        &self,
        user_id: Uuid,
        name: &str,
        slug: &str,
    ) -> Result<Workspace, StorageError> {
        let mut tx = self.pool.begin().await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workspace_memberships WHERE user_id=$1 AND role='OWNER'",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        if count >= 3 {
            return Err(StorageError::QuotaExceeded("workspace ownership limit"));
        }
        let public_signup: bool =
            sqlx::query_scalar("SELECT registration_source='public' FROM users WHERE id=$1")
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await?;
        let id = Uuid::now_v7();
        sqlx::query("INSERT INTO workspaces(id,name,slug,job_limit_per_day,max_active_jobs,webhook_limit_per_day,replay_limit_per_day,onboarding_step,outbound_webhooks_enabled,public_signup) VALUES($1,$2,$3,$4,$5,$6,$7,2,$8,$9)")
            .bind(id)
            .bind(name)
            .bind(slug)
            .bind(if public_signup { 25 } else { 10_000 })
            .bind(if public_signup { 5 } else { 1_000 })
            .bind(if public_signup { 10 } else { 10_000 })
            .bind(if public_signup { 3 } else { 1_000 })
            .bind(!public_signup)
            .bind(public_signup)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO workspace_memberships(workspace_id,user_id,role) VALUES($1,$2,'OWNER')",
        )
        .bind(id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Workspace {
            id,
            name: name.to_owned(),
            slug: slug.to_owned(),
            role: WorkspaceRole::Owner,
        })
    }
    pub async fn add_member(
        &self,
        workspace_id: Uuid,
        email: &str,
        display_name: &str,
        password_hash: &str,
        role: WorkspaceRole,
    ) -> Result<WorkspaceMember, StorageError> {
        let mut tx = self.pool.begin().await?;
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(email)=lower($1))")
                .bind(email)
                .fetch_one(&mut *tx)
                .await?;
        if exists {
            return Err(StorageError::Conflict(
                "a user with this email already exists",
            ));
        }
        let user_id = Uuid::now_v7();
        sqlx::query("INSERT INTO users(id,email,password_hash,display_name) VALUES($1,$2,$3,$4)")
            .bind(user_id)
            .bind(email)
            .bind(password_hash)
            .bind(display_name)
            .execute(&mut *tx)
            .await?;
        let created_at: DateTime<Utc> = sqlx::query_scalar("INSERT INTO workspace_memberships(workspace_id,user_id,role) VALUES($1,$2,$3::workspace_role) RETURNING created_at").bind(workspace_id).bind(user_id).bind(role.as_str()).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(WorkspaceMember {
            user_id,
            email: email.to_owned(),
            display_name: display_name.to_owned(),
            role,
            created_at,
        })
    }
    pub async fn list_members(
        &self,
        workspace_id: Uuid,
    ) -> Result<Vec<WorkspaceMember>, StorageError> {
        sqlx::query_as::<_, MemberRow>("SELECT u.id AS user_id,u.email,u.display_name,m.role::text AS role,m.created_at FROM workspace_memberships m JOIN users u ON u.id=m.user_id WHERE m.workspace_id=$1 ORDER BY m.created_at").bind(workspace_id).fetch_all(&self.pool).await?.into_iter().map(TryInto::try_into).collect()
    }
    pub async fn change_member_role(
        &self,
        workspace_id: Uuid,
        user_id: Uuid,
        role: WorkspaceRole,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let current:Option<String>=sqlx::query_scalar("SELECT role::text FROM workspace_memberships WHERE workspace_id=$1 AND user_id=$2 FOR UPDATE").bind(workspace_id).bind(user_id).fetch_optional(&mut *tx).await?;
        let Some(current) = current else {
            return Ok(false);
        };
        if current == "OWNER" && role != WorkspaceRole::Owner {
            let owners: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM workspace_memberships WHERE workspace_id=$1 AND role='OWNER'",
            )
            .bind(workspace_id)
            .fetch_one(&mut *tx)
            .await?;
            if owners <= 1 {
                return Err(StorageError::Conflict(
                    "the last workspace owner cannot be demoted",
                ));
            }
        }
        sqlx::query("UPDATE workspace_memberships SET role=$3::workspace_role WHERE workspace_id=$1 AND user_id=$2").bind(workspace_id).bind(user_id).bind(role.as_str()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }
    pub async fn remove_member(
        &self,
        workspace_id: Uuid,
        user_id: Uuid,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let role:Option<String>=sqlx::query_scalar("SELECT role::text FROM workspace_memberships WHERE workspace_id=$1 AND user_id=$2 FOR UPDATE").bind(workspace_id).bind(user_id).fetch_optional(&mut *tx).await?;
        let Some(role) = role else {
            return Ok(false);
        };
        if role == "OWNER" {
            let owners: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM workspace_memberships WHERE workspace_id=$1 AND role='OWNER'",
            )
            .bind(workspace_id)
            .fetch_one(&mut *tx)
            .await?;
            if owners <= 1 {
                return Err(StorageError::Conflict(
                    "the last workspace owner cannot be removed",
                ));
            }
        }
        sqlx::query("DELETE FROM workspace_memberships WHERE workspace_id=$1 AND user_id=$2")
            .bind(workspace_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }
    pub async fn create_api_key(
        &self,
        input: NewApiKey<'_>,
    ) -> Result<ApiKeySummary, StorageError> {
        let mut tx = self.pool.begin().await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM api_keys WHERE workspace_id=$1 AND revoked_at IS NULL",
        )
        .bind(input.workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        if count >= 3 {
            return Err(StorageError::QuotaExceeded("active API key limit"));
        }
        let row = sqlx::query_as::<_, ApiKeyRow>("INSERT INTO api_keys (id,workspace_id,created_by,name,key_prefix,key_hash,scopes,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id,name,key_prefix,scopes,expires_at,last_used_at,created_at,revoked_at").bind(Uuid::now_v7()).bind(input.workspace_id).bind(input.user_id).bind(input.name).bind(input.prefix).bind(input.hash).bind(input.scopes).bind(input.expires_at).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(row.into())
    }
    pub async fn list_api_keys(
        &self,
        workspace_id: Uuid,
    ) -> Result<Vec<ApiKeySummary>, StorageError> {
        Ok(sqlx::query_as::<_, ApiKeyRow>("SELECT id,name,key_prefix,scopes,expires_at,last_used_at,created_at,revoked_at FROM api_keys WHERE workspace_id=$1 ORDER BY created_at DESC").bind(workspace_id).fetch_all(&self.pool).await?.into_iter().map(Into::into).collect())
    }
    pub async fn revoke_api_key(&self, workspace_id: Uuid, id: Uuid) -> Result<bool, StorageError> {
        Ok(sqlx::query("UPDATE api_keys SET revoked_at=CURRENT_TIMESTAMP WHERE workspace_id=$1 AND id=$2 AND revoked_at IS NULL").bind(workspace_id).bind(id).execute(&self.pool).await?.rows_affected()==1)
    }
    pub async fn consume_rate_limit(
        &self,
        subject_type: &str,
        subject_id: &str,
        limit: i32,
    ) -> Result<bool, StorageError> {
        let count: i32 = sqlx::query_scalar("INSERT INTO rate_limit_windows(subject_type,subject_id,window_started_at,request_count) VALUES ($1,$2,date_trunc('minute',CURRENT_TIMESTAMP),1) ON CONFLICT(subject_type,subject_id,window_started_at) DO UPDATE SET request_count=rate_limit_windows.request_count+1 RETURNING request_count").bind(subject_type).bind(subject_id).fetch_one(&self.pool).await?;
        Ok(count <= limit)
    }
    pub async fn audit(
        &self,
        identity: &SecurityIdentity,
        action: &str,
        resource_type: &str,
        resource_id: Option<&str>,
        metadata: Value,
    ) -> Result<(), StorageError> {
        sqlx::query("INSERT INTO audit_logs(id,workspace_id,actor_user_id,actor_api_key_id,action,resource_type,resource_id,metadata) VALUES($1,$2,$3,$4,$5,$6,$7,$8)").bind(Uuid::now_v7()).bind(identity.workspace_id).bind(identity.user_id).bind(identity.api_key_id).bind(action).bind(resource_type).bind(resource_id).bind(metadata).execute(&self.pool).await?;
        Ok(())
    }
}

#[derive(FromRow)]
struct CredentialRow {
    id: Uuid,
    email: String,
    display_name: String,
    password_hash: String,
}
#[derive(FromRow)]
struct UserProfileRow {
    id: Uuid,
    email: String,
    display_name: String,
    email_verified: bool,
    created_at: DateTime<Utc>,
}
impl From<UserProfileRow> for UserProfile {
    fn from(row: UserProfileRow) -> Self {
        Self {
            id: row.id,
            email: row.email,
            display_name: row.display_name,
            email_verified: row.email_verified,
            created_at: row.created_at,
        }
    }
}
impl From<CredentialRow> for UserCredential {
    fn from(r: CredentialRow) -> Self {
        Self {
            id: r.id,
            email: r.email,
            display_name: r.display_name,
            password_hash: r.password_hash,
        }
    }
}
#[derive(FromRow)]
struct IdentityRow {
    user_id: Option<Uuid>,
    api_key_id: Option<Uuid>,
    workspace_id: Uuid,
    role: String,
    scopes: Vec<String>,
}
impl TryFrom<IdentityRow> for SecurityIdentity {
    type Error = StorageError;
    fn try_from(r: IdentityRow) -> Result<Self, Self::Error> {
        Ok(Self {
            user_id: r.user_id,
            api_key_id: r.api_key_id,
            workspace_id: r.workspace_id,
            role: parse_role(&r.role)?,
            scopes: r.scopes,
        })
    }
}
#[derive(FromRow)]
struct WorkspaceRow {
    id: Uuid,
    name: String,
    slug: String,
    role: String,
}
impl TryFrom<WorkspaceRow> for Workspace {
    type Error = StorageError;
    fn try_from(r: WorkspaceRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: r.id,
            name: r.name,
            slug: r.slug,
            role: parse_role(&r.role)?,
        })
    }
}
#[derive(FromRow)]
struct ApiKeyRow {
    id: Uuid,
    name: String,
    key_prefix: String,
    scopes: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
}
impl From<ApiKeyRow> for ApiKeySummary {
    fn from(r: ApiKeyRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            key_prefix: r.key_prefix,
            scopes: r.scopes,
            expires_at: r.expires_at,
            last_used_at: r.last_used_at,
            created_at: r.created_at,
            revoked_at: r.revoked_at,
        }
    }
}
#[derive(FromRow)]
struct MemberRow {
    user_id: Uuid,
    email: String,
    display_name: String,
    role: String,
    created_at: DateTime<Utc>,
}
impl TryFrom<MemberRow> for WorkspaceMember {
    type Error = StorageError;
    fn try_from(r: MemberRow) -> Result<Self, Self::Error> {
        Ok(Self {
            user_id: r.user_id,
            email: r.email,
            display_name: r.display_name,
            role: parse_role(&r.role)?,
            created_at: r.created_at,
        })
    }
}
fn parse_role(value: &str) -> Result<WorkspaceRole, StorageError> {
    match value {
        "OWNER" => Ok(WorkspaceRole::Owner),
        "ADMIN" => Ok(WorkspaceRole::Admin),
        "DEVELOPER" => Ok(WorkspaceRole::Developer),
        "VIEWER" => Ok(WorkspaceRole::Viewer),
        other => Err(StorageError::InvalidRole(other.to_owned())),
    }
}
