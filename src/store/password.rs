use super::*;
use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use std::sync::OnceLock;

fn username(value: &str) -> Result<String> {
    let value = value.trim().to_ascii_lowercase();
    require(
        (3..=64).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "Username must be 3..64 ASCII letters, digits, ., _ or -",
    )?;
    Ok(value)
}
fn password_hash(password: &str) -> Result<String> {
    let salt = SaltString::encode_b64(Uuid::new_v4().as_bytes())
        .map_err(|_| Error::Invalid("Cannot generate password salt".into()))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|v| v.to_string())
        .map_err(|_| Error::Invalid("Cannot hash password".into()))
}
fn token_hash(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

impl Store {
    /// Admin-only provisioning. The HTTP runtime has no permission to set passwords.
    pub async fn set_password(&self, p: &Principal, login: &str, password: String) -> Result<()> {
        let login = username(login)?;
        require(
            (12..=256).contains(&password.len()),
            "Password must contain 12..256 UTF-8 bytes",
        )?;
        let hashed = tokio::task::spawn_blocking(move || password_hash(&password))
            .await
            .map_err(|_| Error::Invalid("Password worker failed".into()))??;
        let mut tx = self.identity_transaction(p).await?;
        sqlx::query(
            "INSERT INTO users(id,issuer,subject) VALUES($1,$2,$3) ON CONFLICT(id) DO NOTHING",
        )
        .bind(p.user_id())
        .bind(&p.issuer)
        .bind(&p.subject)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO login_credentials(user_id,username,password_hash) VALUES($1,$2,$3) ON CONFLICT(user_id) DO UPDATE SET username=excluded.username,password_hash=excluded.password_hash,failed_attempts=0,locked_until=NULL,changed_at=clock_timestamp()")
            .bind(p.user_id()).bind(login).bind(hashed).execute(&mut *tx).await?;
        sqlx::query("UPDATE login_sessions SET revoked=true WHERE user_id=$1")
            .bind(p.user_id())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn password_login(&self, login: &str, password: String) -> Result<Value> {
        let _slot = self
            .login_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Rule {
                code: "RATE_LIMITED",
                message: "Too many login attempts; try again later".into(),
                entities: json!({}),
            })?;
        let login = username(login).map_err(|_| Error::Unauthorized)?;
        if password.is_empty() || password.len() > 256 {
            return Err(Error::Unauthorized);
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('sumi.login',$1,true),set_config('lock_timeout','5s',true),set_config('statement_timeout','15s',true)").bind(&login).execute(&mut *tx).await?;
        let row=sqlx::query("SELECT user_id,password_hash,coalesce(locked_until>clock_timestamp(),false) AS locked FROM login_credentials WHERE username=$1 FOR UPDATE").bind(login).fetch_optional(&mut *tx).await?;
        let stored = row.as_ref().map(|r| r.get::<String, _>("password_hash"));
        let valid = tokio::task::spawn_blocking(move || {
            static DUMMY: OnceLock<String> = OnceLock::new();
            let encoded = stored.as_deref().unwrap_or_else(|| {
                DUMMY.get_or_init(|| {
                    password_hash("dummy-password-unavailable")
                        .expect("Argon2 default parameters are valid")
                })
            });
            let verified = PasswordHash::new(encoded).is_ok_and(|hash| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &hash)
                    .is_ok()
            });
            stored.is_some() && verified
        })
        .await
        .map_err(|_| Error::Unauthorized)?;
        let Some(row) = row else {
            return Err(Error::Unauthorized);
        };
        let user_id: Uuid = row.try_get("user_id")?;
        sqlx::query("SELECT set_config('sumi.user_id',$1,true)")
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await?;
        if !valid || row.get::<bool, _>("locked") {
            sqlx::query("UPDATE login_credentials SET failed_attempts=CASE WHEN locked_until>clock_timestamp() THEN failed_attempts ELSE failed_attempts+1 END,locked_until=CASE WHEN locked_until>clock_timestamp() THEN locked_until WHEN failed_attempts>=4 THEN clock_timestamp()+interval '15 minutes' ELSE NULL END WHERE user_id=$1").bind(user_id).execute(&mut *tx).await?;
            tx.commit().await?;
            return Err(Error::Unauthorized);
        }
        let active: bool = sqlx::query_scalar("SELECT status='active' FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
        if !active {
            return Err(Error::Unauthorized);
        }
        sqlx::query(
            "UPDATE login_credentials SET failed_attempts=0,locked_until=NULL WHERE user_id=$1",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        let token = format!(
            "sumi_{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let expiry:chrono::DateTime<chrono::Utc>=sqlx::query_scalar("INSERT INTO login_sessions(token_hash,user_id,expires_at) VALUES($1,$2,clock_timestamp()+interval '30 days') RETURNING expires_at")
            .bind(token_hash(&token)).bind(user_id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(json!({"access_token":token,"token_type":"Bearer","expires_at":expiry,"read_only":true}))
    }

    pub async fn password_principal(&self, token: &str) -> Result<Principal> {
        if token.len() != 69 || !token.starts_with("sumi_") {
            return Err(Error::Unauthorized);
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('sumi.session_hash',$1,true)")
            .bind(token_hash(token))
            .execute(&mut *tx)
            .await?;
        let user_id:Uuid=sqlx::query_scalar("SELECT user_id FROM login_sessions WHERE token_hash=$1 AND NOT revoked AND expires_at>clock_timestamp()")
            .bind(token_hash(token)).fetch_optional(&mut *tx).await?.ok_or(Error::Unauthorized)?;
        sqlx::query("SELECT set_config('sumi.user_id',$1,true)")
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await?;
        let user = sqlx::query("SELECT issuer,subject FROM users WHERE id=$1 AND status='active'")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Unauthorized)?;
        let principal = Principal {
            issuer: user.try_get("issuer")?,
            subject: user.try_get("subject")?,
            client_id: "sumi-password-app".into(),
            scopes: ["sumi:read".to_owned()].into_iter().collect(),
        };
        tx.commit().await?;
        Ok(principal)
    }

    pub async fn password_logout(&self, p: &Principal, token: &str) -> Result<()> {
        let mut tx = self.identity_transaction(p).await?;
        sqlx::query("UPDATE login_sessions SET revoked=true WHERE token_hash=$1 AND user_id=$2")
            .bind(token_hash(token))
            .bind(p.user_id())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
