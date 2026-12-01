use super::*;
use axum::http::Method;

const PREFIX: &str = "/apps/sumi";
const RESOURCE: &str = "https://ledger.example.test/apps/sumi/mcp";

async fn request(
    router: &axum::Router,
    subject: &str,
    scope: &str,
    method: Method,
    path: &str,
) -> (StatusCode, Value) {
    let mut claims = common::claims(subject);
    claims["aud"] = json!(RESOURCE);
    claims["scope"] = json!(scope);
    claims["client_id"] = json!("sumi-ios");
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(format!("{PREFIX}/api/v1{path}"))
                .header("host", "ledger.example.test")
                .header(
                    "authorization",
                    format!("Bearer {}", common::token(&claims)),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

pub(super) async fn acceptance(store: &Store, admin: &PgPool) {
    password_acceptance(store, admin).await;
    let (p, ledger) = user(store, "mobile-alice").await;
    let bank = account(store, &p, ledger, "mobile-bank", "CNY").await;
    let fee_account = account(store, &p, ledger, "mobile-fee-account", "CNY").await;
    opening(store, &p, ledger, bank, "CNY", "100000").await;
    let source_version = source(
        store,
        &p,
        ledger,
        "mobile-source",
        "statement",
        json!({"row":"Coffee & Tea CNY 10.00"}),
    )
    .await;
    let observed = observations(store,&p,ledger,"mobile-observation",json!([{
        "source_version_id":source_version,"record_locator":"/row","extractor":"test","reason":"synthetic statement",
        "payload":{"type":"movement","account_id":bank,"money":{"currency":"CNY","amount_minor":"1000"},"direction":"out","posted_on":"2026-01-31"}
    }])).await;
    let observation = id(&observed["data"]["observations"][0]["observation"]["id"]);
    let mut purchase = expense(bank, "1000");
    purchase["merchant"] = json!("Coffee & Tea");
    purchase["description"] = json!("synthetic café receipt");
    purchase["evidence_refs"] = json!([{"observation_id":observation,"version":1}]);
    let transaction = created_id(&create(store, &p, ledger, "mobile-purchase", purchase).await);
    let mut newer = expense(bank, "2000");
    newer["occurred_on"] = json!("2026-02-02");
    newer["movement"]["posted_on"] = json!("2026-02-02");
    newer["fees"] = json!([{"payment_account_id":fee_account,"money":{"currency":"CNY","amount_minor":"10"},"posted_on":"2026-02-02","allocations":[]}]);
    let newest = created_id(&create(store, &p, ledger, "mobile-newer", newer).await);
    let mut undated = expense(bank, "3000");
    undated["occurred_on"] = Value::Null;
    let undated_id = created_id(&create(store, &p, ledger, "mobile-undated", undated).await);

    let auth = sumi::auth::Auth::new(
        "https://auth.sumi.test/".into(),
        RESOURCE.into(),
        serde_json::from_str(include_str!("../fixtures/jwks.json")).unwrap(),
    )
    .unwrap();
    let router = server::router(store.clone(), auth);
    let public = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("{PREFIX}/api/v1/config"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(public.status(), StatusCode::OK);
    let config: Value =
        serde_json::from_slice(&public.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(config["resource"], RESOURCE);
    assert_eq!(config["scopes"], json!(["sumi:read"]));
    let (status, bootstrap) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::POST,
        "/bootstrap",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bootstrap}");
    assert_eq!(bootstrap["data"]["ledger"]["id"], json!(ledger));
    assert!(bootstrap["data"]["currencies"].as_array().unwrap().len() > 1);
    let initial_revision = bootstrap["ledger_revision"].clone();
    assert_eq!(
        request(
            &router,
            "mobile-alice",
            "sumi:read",
            Method::POST,
            "/bootstrap"
        )
        .await
        .1["ledger_revision"],
        initial_revision
    );
    assert_eq!(
        request(
            &router,
            "mobile-alice",
            "sumi:write",
            Method::POST,
            "/bootstrap"
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "mobile-alice",
            "sumi:read",
            Method::POST,
            "/transactions"
        )
        .await
        .0,
        StatusCode::METHOD_NOT_ALLOWED
    );

    let (status, page) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        "/transactions?kind=expense&limit=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["data"]["items"][0]["id"], json!(newest));
    assert!(
        page["data"]["items"][0]["transaction"]["movement"]["money"]["amount_minor"].is_string()
    );
    let cursor = page["data"]["next_cursor"].as_str().unwrap();
    let cursor = url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>();
    let next = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/transactions?kind=expense&limit=1&cursor={cursor}"),
    )
    .await
    .1;
    assert_eq!(next["data"]["items"][0]["id"], json!(transaction), "{next}");
    let (_, all) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        "/transactions?kind=expense",
    )
    .await;
    assert_eq!(
        all["data"]["items"].as_array().unwrap().last().unwrap()["id"],
        json!(undated_id)
    );
    let (_, searched) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        "/transactions?q=coffee%20%26%20tea",
    )
    .await;
    assert_eq!(searched["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(searched["data"]["items"][0]["id"], json!(transaction));
    let (_, by_fee) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/transactions?account_id={fee_account}"),
    )
    .await;
    assert_eq!(by_fee["data"]["items"][0]["id"], json!(newest), "{by_fee}");
    let (_, dates) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        "/transactions?from=2026-01-30&before=2026-02-02",
    )
    .await;
    assert_eq!(dates["data"]["items"].as_array().unwrap().len(), 1);
    for path in [
        "/transactions?limit=0",
        "/transactions?kind=made_up",
        "/transactions?currency=BAD",
        "/transactions?from=tomorrow",
        "/transactions?ledger_id=other",
        "/transactions/not-a-uuid",
    ] {
        let (status, body) = request(&router, "mobile-alice", "sumi:read", Method::GET, path).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {body}");
        assert_eq!(body["error"]["code"], "INVALID_FIELD");
    }
    let (_, detail) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/transactions/{transaction}"),
    )
    .await;
    assert_eq!(detail["data"]["current"]["id"], json!(transaction));
    assert_eq!(
        detail["data"]["sources"][0]["source_version_id"],
        json!(source_version)
    );
    assert_eq!(detail["data"]["sources"][0]["record_locator"], "/row");
    assert_eq!(detail["data"]["sources"][0]["needs_review"], false);
    let operation = id(&detail["data"]["history"][0]["operation_id"]);
    let (_, audit) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/operations/{operation}"),
    )
    .await;
    assert_eq!(audit["data"]["client_id"], "test-client");
    let (_, doc) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/sources/{source_version}?record_locator=%2Frow"),
    )
    .await;
    assert_eq!(doc["data"]["excerpt"], "Coffee & Tea CNY 10.00");
    let newer_source = source(
        store,
        &p,
        ledger,
        "mobile-source-update",
        "statement",
        json!({"row":"Updated source"}),
    )
    .await;
    assert_ne!(newer_source, source_version);
    let (_, historical_source) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/transactions/{transaction}"),
    )
    .await;
    assert_eq!(
        historical_source["data"]["sources"][0]["source_version_id"],
        json!(source_version)
    );
    assert_eq!(
        historical_source["data"]["sources"][0]["needs_review"],
        true
    );
    let (_, original_doc) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/sources/{source_version}?record_locator=%2Frow"),
    )
    .await;
    assert_eq!(original_doc["data"]["excerpt"], "Coffee & Tea CNY 10.00");

    let (_, bob) = request(
        &router,
        "mobile-bob",
        "sumi:read",
        Method::POST,
        "/bootstrap",
    )
    .await;
    assert_ne!(bob["data"]["ledger"]["id"], json!(ledger));
    for path in [
        format!("/transactions/{transaction}"),
        format!("/sources/{source_version}"),
        format!("/operations/{operation}"),
    ] {
        assert_eq!(
            request(&router, "mobile-bob", "sumi:read", Method::GET, &path)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }
    create(store, &p, ledger, "mobile-change", expense(bank, "1")).await;
    let (status, stale) = request(
        &router,
        "mobile-alice",
        "sumi:read",
        Method::GET,
        &format!("/transactions?kind=expense&limit=1&cursor={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(stale["error"]["code"], "CURSOR_STALE");
    sqlx::query("UPDATE authorization_grants SET status='revoked' WHERE ledger_id=$1 AND client_id='sumi-ios'").bind(ledger).execute(admin).await.unwrap();
    assert_eq!(
        request(
            &router,
            "mobile-alice",
            "sumi:read",
            Method::POST,
            "/bootstrap"
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "mobile-alice",
            "sumi:read",
            Method::GET,
            "/transactions"
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

async fn local_request(
    router: &axum::Router,
    token: Option<&str>,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("{PREFIX}/api/v1{path}"))
        .header("host", "ledger.example.test")
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(serde_json::to_vec(&body).unwrap())
    };
    let response = router
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn password_acceptance(store: &Store, admin: &PgPool) {
    let p = common::principal("password-alice");
    let owner = Store::new(admin.clone());
    owner
        .set_password(&p, "Alice.Test", "synthetic-test-password".into())
        .await
        .unwrap();
    assert!(
        store
            .set_password(&p, "alice.test", "runtime-must-not-set-password".into())
            .await
            .is_err()
    );
    let router = server::router(
        store.clone(),
        sumi::auth::Auth::password_only(RESOURCE.into()).unwrap(),
    );
    for (username, password) in [("alice.test", "wrong"), ("missing.user", "wrong")] {
        let (status, body) = local_request(
            &router,
            None,
            Method::POST,
            "/auth/login",
            json!({"username":username,"password":password}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "INVALID_CREDENTIALS");
    }
    let (status, login) = local_request(
        &router,
        None,
        Method::POST,
        "/auth/login",
        json!({"username":" ALICE.TEST ","password":"synthetic-test-password"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let token = login["access_token"].as_str().unwrap();
    assert_eq!(token.len(), 69);
    let hash: String = sqlx::query_scalar("SELECT token_hash FROM login_sessions WHERE user_id=$1")
        .bind(p.user_id())
        .fetch_one(admin)
        .await
        .unwrap();
    assert!(!hash.contains(token));
    let hashed_password: String =
        sqlx::query_scalar("SELECT password_hash FROM login_credentials WHERE user_id=$1")
            .bind(p.user_id())
            .fetch_one(admin)
            .await
            .unwrap();
    assert!(hashed_password.starts_with("$argon2id$"));
    let (status, bootstrap) = local_request(
        &router,
        Some(token),
        Method::POST,
        "/bootstrap",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bootstrap}");
    assert_eq!(bootstrap["data"]["ledger"]["id"], json!(p.ledger_id()));
    let identity = store.password_principal(token).await.unwrap();
    assert!(identity.scopes.contains("sumi:read"));
    assert!(!identity.scopes.contains("sumi:write"));
    assert!(store.accounts_upsert(&identity,parse(json!({"ledger_id":p.ledger_id(),"idempotency_key":"local-write-denied","name":"forbidden","kind":"asset","currency":"CNY"}))).await.is_err());
    let exported = report(store, &identity, p.ledger_id(), "export").await;
    assert!(
        exported["data"]["tables"]
            .get("login_credentials")
            .is_none()
    );
    assert!(!exported.to_string().contains(&hashed_password));
    assert_eq!(
        local_request(
            &router,
            Some(token),
            Method::POST,
            "/auth/logout",
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        local_request(
            &router,
            Some(token),
            Method::POST,
            "/bootstrap",
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );

    let (_, second) = local_request(
        &router,
        None,
        Method::POST,
        "/auth/login",
        json!({"username":"alice.test","password":"synthetic-test-password"}),
    )
    .await;
    let second = second["access_token"].as_str().unwrap();
    for _ in 0..5 {
        assert_eq!(
            local_request(
                &router,
                None,
                Method::POST,
                "/auth/login",
                json!({"username":"alice.test","password":"wrong"})
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        local_request(
            &router,
            None,
            Method::POST,
            "/auth/login",
            json!({"username":"alice.test","password":"synthetic-test-password"})
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    owner
        .set_password(&p, "alice.test", "new-synthetic-password".into())
        .await
        .unwrap();
    assert_eq!(
        local_request(
            &router,
            Some(second),
            Method::GET,
            "/transactions",
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (_, third) = local_request(
        &router,
        None,
        Method::POST,
        "/auth/login",
        json!({"username":"alice.test","password":"new-synthetic-password"}),
    )
    .await;
    let third = third["access_token"].as_str().unwrap();
    sqlx::query("UPDATE authorization_grants SET status='revoked' WHERE ledger_id=$1 AND client_id='sumi-password-app'").bind(p.ledger_id()).execute(admin).await.unwrap();
    assert_eq!(
        local_request(
            &router,
            Some(third),
            Method::POST,
            "/bootstrap",
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query(
        "UPDATE login_sessions SET expires_at=clock_timestamp()-interval '1 day' WHERE user_id=$1",
    )
    .bind(p.user_id())
    .execute(admin)
    .await
    .unwrap();
    assert_eq!(
        local_request(
            &router,
            Some(third),
            Method::GET,
            "/transactions",
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}
