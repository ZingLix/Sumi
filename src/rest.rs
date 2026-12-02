//! Read-only mobile API. REST and MCP share the same resource, identity and grants.
use crate::{
    api::{AccountsList, OperationsGet, SourcesGet},
    auth::{Auth, Principal},
    error::Error,
    store::Store,
};
use axum::{
    Extension, Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionQuery {
    pub from: Option<NaiveDate>,
    pub before: Option<NaiveDate>,
    pub account_id: Option<Uuid>,
    pub currency: Option<String>,
    pub kind: Option<String>,
    pub q: Option<String>,
    #[serde(default)]
    pub include_voided: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceQuery {
    record_locator: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountQuery {
    as_of: Option<NaiveDate>,
    cursor: Option<String>,
    limit: Option<u32>,
}

pub struct ApiError(pub Error);
impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        Self(error)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = self.0.body();
        let status = match body["code"].as_str() {
            Some("FORBIDDEN") => StatusCode::FORBIDDEN,
            Some("INVALID_CREDENTIALS") => StatusCode::UNAUTHORIZED,
            Some("RATE_LIMITED") => StatusCode::TOO_MANY_REQUESTS,
            Some("NOT_FOUND") => StatusCode::NOT_FOUND,
            Some("DATABASE_BUSY" | "DATABASE_UNAVAILABLE") => StatusCode::SERVICE_UNAVAILABLE,
            Some(
                "VERSION_CONFLICT"
                | "CONSTRAINT_CONFLICT"
                | "CURSOR_STALE"
                | "IDEMPOTENCY_CONFLICT",
            ) => StatusCode::CONFLICT,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        (status, Json(json!({"error":body}))).into_response()
    }
}
fn query<T>(value: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    value
        .map(|Query(v)| v)
        .map_err(|_| ApiError(Error::Invalid("Invalid query parameters".into())))
}
fn uuid(value: &str) -> Result<Uuid, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError(Error::Invalid("Invalid entity ID".into())))
}

pub fn config(auth: &Auth) -> Value {
    json!({"api_version":"1","base_url":auth.public_url().base_url,
        "resource":auth.public_url().resource_url,"issuer":auth.issuer(),
        "scopes":["sumi:read"],"read_only":true,"auth_method":"password"})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    username: String,
    password: String,
}
pub fn login_router(store: Store, auth: Auth) -> Router {
    Router::new()
        .route("/auth/login", post(login))
        .with_state(store)
        .route_layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let auth = auth.clone();
                async move {
                    if request
                        .headers()
                        .get(axum::http::header::HOST)
                        .and_then(|v| v.to_str().ok())
                        != Some(auth.public_url().authority.as_str())
                    {
                        return (StatusCode::BAD_REQUEST, "Invalid Host").into_response();
                    }
                    if request
                        .headers()
                        .get(axum::http::header::ORIGIN)
                        .is_some_and(|v| v.to_str().ok() != Some(auth.public_url().origin.as_str()))
                    {
                        return StatusCode::FORBIDDEN.into_response();
                    }
                    next.run(request).await
                }
            },
        ))
        .layer(tower_http::limit::RequestBodyLimitLayer::new(4096))
}
async fn login(
    State(store): State<Store>,
    body: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let Json(body) = body.map_err(|_| ApiError(Error::Invalid("Invalid login request".into())))?;
    Ok(Json(
        store.password_login(&body.username, body.password).await?,
    ))
}

pub fn router(store: Store) -> Router {
    Router::new()
        .route("/bootstrap", post(bootstrap))
        .route("/transactions", get(transactions))
        .route("/transactions/{id}", get(transaction))
        .route("/sources/{id}", get(source))
        .route("/accounts", get(accounts))
        .route("/operations/{id}", get(operation))
        .route("/auth/logout", post(logout))
        .with_state(store)
}
async fn logout(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    headers: axum::http::HeaderMap,
) -> Result<StatusCode, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError(Error::Unauthorized))?;
    store.password_logout(&p, token).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn bootstrap(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(store.mobile_bootstrap(&p).await?))
}
async fn transactions(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    q: Result<Query<TransactionQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(store.mobile_transactions(&p, query(q)?).await?))
}
async fn transaction(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(store.mobile_transaction(&p, uuid(&id)?).await?))
}
async fn operation(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        store
            .operations_get(
                &p,
                OperationsGet {
                    ledger_id: p.ledger_id(),
                    operation_id: Some(uuid(&id)?),
                    idempotency_key: None,
                    tool: None,
                },
            )
            .await?,
    ))
}
async fn source(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    q: Result<Query<SourceQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        store
            .sources_get(
                &p,
                SourcesGet {
                    ledger_id: p.ledger_id(),
                    source_id: None,
                    source_version_id: Some(uuid(&id)?),
                    record_locator: query(q)?.record_locator,
                },
            )
            .await?,
    ))
}
async fn accounts(
    State(store): State<Store>,
    Extension(p): Extension<Principal>,
    q: Result<Query<AccountQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let q = query(q)?;
    Ok(Json(
        store
            .accounts_list(
                &p,
                AccountsList {
                    ledger_id: p.ledger_id(),
                    as_of: q.as_of,
                    include_system: false,
                    cursor: q.cursor,
                    limit: q.limit,
                },
            )
            .await?,
    ))
}
