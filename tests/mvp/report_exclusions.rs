use super::*;

async fn refund(
    store: &Store,
    p: &Principal,
    ledger: Uuid,
    original: Uuid,
    destination: Uuid,
    amount: &str,
    allocations: Value,
) {
    let key = format!("refund-{original}");
    let principal = json!({"currency":"CNY", "amount_minor":amount});
    let data = tx(json!({
        "kind":"refund", "original_transaction_id":original, "receipt_account_id":destination,
        "posted_on":"2026-02-01", "money":principal, "original_money":principal,
        "refund_allocations":allocations
    }));
    create(store, p, ledger, &key, data).await;
}

pub async fn acceptance(store: &Store) {
    let (p, ledger) = user(store, "report-exclusions").await;
    let card = account(store, &p, ledger, "Separate card", "CNY").await;
    let bank = account(store, &p, ledger, "Bank", "CNY").await;
    let prefs = store.preferences_update(&p, parse(json!({
        "ledger_id":ledger, "idempotency_key":"labels", "expected_version":1, "reason":"Identify family payments",
        "tags":[{"name":"Family payment"}], "categories":[{"name":"Food","kind":"expense"}]
    }))).await.unwrap();
    let family = id(&prefs["data"]["preferences"]["tags"][0]["id"]);
    let food = id(&prefs["data"]["preferences"]["categories"][0]["id"]);

    let separate =
        created_id(&create(store, &p, ledger, "card charge", expense(card, "10000")).await);
    refund(store, &p, ledger, separate, bank, "2000", json!([])).await;

    let tagged_allocation = Uuid::new_v4();
    let untagged_allocation = Uuid::new_v4();
    let mut mixed = expense(bank, "10000");
    mixed["allocations"] = json!([
        {"allocation_id":tagged_allocation, "category_id":food, "amount_minor":"4000", "tags":[family]},
        {"allocation_id":untagged_allocation, "category_id":food, "amount_minor":"6000"}
    ]);
    let split = created_id(&create(store, &p, ledger, "split", mixed.clone()).await);
    refund(
        store,
        &p,
        ledger,
        split,
        card,
        "3000",
        json!([
            {"allocation_id":tagged_allocation, "amount_minor":"2000"},
            {"allocation_id":untagged_allocation, "amount_minor":"1000"}
        ]),
    )
    .await;
    let mut labeled = expense(bank, "2000");
    labeled["tags"] = json!([family]);
    let whole = created_id(&create(store, &p, ledger, "whole", labeled).await);
    refund(store, &p, ledger, whole, bank, "500", json!([])).await;

    mixed["occurred_on"] = Value::Null;
    create(store, &p, ledger, "undated", mixed).await;
    let default = report(store, &p, ledger, "income_expense").await;
    assert_eq!(default["data"]["totals"][0]["net_expense_minor"], "16500");
    for (accounts, tags, expected) in [
        (vec![card], vec![], "8500"),
        (vec![], vec![family], "13000"),
        (vec![card], vec![family], "5000"),
    ] {
        let filtered = store
            .reports_get(
                &p,
                parse(json!({
                    "ledger_id":ledger, "report":"by_category","exclude_account_ids":accounts,
                    "exclude_tag_ids":tags, "display_currency":"USD"
                })),
            )
            .await
            .unwrap();
        assert_eq!(filtered["ledger_revision"], default["ledger_revision"]);
        let data = &filtered["data"];
        assert_eq!(data["totals"][0]["net_expense_minor"], expected);
        if !accounts.is_empty() && !tags.is_empty() {
            assert_eq!(data["totals"][0]["gross_expense_minor"], "6000");
            assert_eq!(data["totals"][0]["refund_minor"], "1000");
            assert_eq!(data["by_category"].as_array().unwrap().len(), 1);
            assert_eq!(
                data["by_category"][0]["totals"]["net_expense_minor"],
                "5000"
            );
            assert_eq!(
                data["undated_transaction_ids"][0]["money"]["amount_minor"],
                "6000"
            );
            assert!(
                data["display_totals"]["missing_components"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["transaction_id"] == json!(split)
                        && c["money"]["amount_minor"] == "6000")
            );
        }
    }
    assert_eq!(default, report(store, &p, ledger, "income_expense").await);
    assert!(
        store
            .reports_get(
                &p,
                parse(json!({
                    "ledger_id":ledger,"report":"account_balances","exclude_account_ids":[bank]
                }))
            )
            .await
            .is_err()
    );
}
