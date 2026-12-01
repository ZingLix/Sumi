use super::*;

pub async fn acceptance(store: &Store) {
    let (p, ledger) = user(store, "project-books").await;
    let card = account(store, &p, ledger, "Card", "CNY").await;
    let prefs = store
        .preferences_update(
            &p,
            parse(json!({
                "ledger_id":ledger, "idempotency_key":"create-project", "expected_version":1,
                "reason":"Group parts for a workstation",
                "tags":[{"name":"Workstation","is_project":true},{"name":"Online purchase"}]
            })),
        )
        .await
        .unwrap();
    let projects = prefs["data"]["preferences"]["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1);
    let project = id(&projects[0]["id"]);
    let mut first = expense(card, "70000");
    first["tags"] = json!([project]);
    create(store, &p, ledger, "first component", first).await;

    // Assign an existing split purchase without altering the original charge.
    let mut second = expense(card, "65000");
    second["occurred_on"] = json!("2026-02-01");
    second["movement"]["posted_on"] = json!("2026-02-01");
    let component = Uuid::new_v4();
    second["allocations"] = json!([
        {"allocation_id":component, "amount_minor":"50000"},
        {"amount_minor":"15000"}
    ]);
    let purchase = created_id(&create(store, &p, ledger, "mixed purchase", second).await);
    let mut existing = current(&journal(store, &p, ledger, purchase).await);
    let part = existing["allocations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|a| a["allocation_id"] == json!(component))
        .unwrap();
    part["tags"] = json!([project]);
    revise(store, &p, ledger, "assign component", purchase, existing).await;
    let detail = journal(store, &p, ledger, purchase).await;
    assert_eq!(detail["data"]["journal"].as_array().unwrap().len(), 1);

    let mut refund = tx(
        json!({"kind":"refund","original_transaction_id":purchase,"receipt_account_id":card,
        "money":{"currency":"CNY","amount_minor":"10000"},"original_money":{"currency":"CNY","amount_minor":"10000"},
        "refund_allocations":[{"allocation_id":component,"amount_minor":"10000"}],"posted_on":"2026-03-01"}),
    );
    refund["occurred_on"] = json!("2026-03-01");
    create(store, &p, ledger, "refunded component", refund).await;

    let project_report =
        || parse(json!({"ledger_id":ledger,"report":"by_category","tag_id":project}));
    let result = store.reports_get(&p, project_report()).await.unwrap();
    let totals = &result["data"]["totals"][0];
    assert_eq!(totals["gross_expense_minor"], "120000");
    assert_eq!(totals["refund_minor"], "10000");
    assert_eq!(totals["net_expense_minor"], "110000");
    let february = store
        .reports_get(
            &p,
            parse(json!({"ledger_id":ledger,"report":"income_expense",
        "from":"2026-02-01","before":"2026-03-01","exclude_tag_ids":[project]})),
        )
        .await
        .unwrap();
    assert_eq!(february["data"]["totals"][0]["net_expense_minor"], "15000");

    // A client that omits is_project on rename or archive preserves the classification.
    let archived = store.preferences_update(&p, parse(json!({
        "ledger_id":ledger,"idempotency_key":"archive","expected_version":2,"reason":"Finished purchase",
        "tags":[{"id":project,"expected_version":1,"name":"Completed workstation","active":false}]
    }))).await.unwrap();
    assert_eq!(
        archived["data"]["preferences"]["projects"][0]["active"],
        false
    );
    let context = store.context(&p).await.unwrap();
    assert_eq!(
        context["data"]["preferences"]["projects"][0]["id"],
        json!(project)
    );
    assert_eq!(
        context["data"]["preferences"]["projects"][0]["name"],
        "Completed workstation"
    );
    assert_eq!(
        store.reports_get(&p, project_report()).await.unwrap()["data"],
        result["data"]
    );

    // Reclassifying an existing tag is an audited preference and tag change.
    let ordinary = prefs["data"]["preferences"]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Online purchase")
        .unwrap();
    let promoted = store.preferences_update(&p, parse(json!({
        "ledger_id":ledger,"idempotency_key":"promote","expected_version":3,"reason":"Track as project",
        "tags":[{"id":ordinary["id"],"expected_version":1,"name":"Online purchase","is_project":true}]
    }))).await.unwrap();
    let projects = promoted["data"]["preferences"]["projects"]
        .as_array()
        .unwrap();
    assert_eq!(projects.len(), 2);
    assert_eq!(
        projects.iter().find(|t| t["id"] == ordinary["id"]).unwrap()["version"],
        2
    );
}
