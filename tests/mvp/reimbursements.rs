use super::*;

fn money(currency: &str, amount: &str) -> Value {
    json!({"currency":currency, "amount_minor":amount})
}

async fn advance(
    store: &Store,
    p: &Principal,
    ledger: Uuid,
    card: Uuid,
    key: &str,
    gross: &str,
    claim: &str,
) -> Uuid {
    let mut data = expense(card, gross);
    data["movement"]["money"] = money("USD", gross);
    data["movement"]["reimbursable_minor"] = json!(claim);
    created_id(&create(store, p, ledger, key, data).await)
}

pub async fn acceptance(store: &Store) {
    let (p, ledger) = user(store, "reimbursement-tests").await;
    let card = account(store, &p, ledger, "USD card", "USD").await;
    let bank = account(store, &p, ledger, "CNY bank", "CNY").await;
    let mixed = advance(store, &p, ledger, card, "mixed", "12500", "10000").await;
    let full = advance(store, &p, ledger, card, "full", "2000", "2000").await;
    let before =
        |date: &str| parse(json!({"ledger_id":ledger, "report":"reimbursements", "before":date}));
    let january = store.reports_get(&p, before("2026-02-01")).await.unwrap();
    assert_eq!(january["data"]["outstanding_by_currency"]["USD"], "12000");

    // One February bank deposit settles all of one advance and part of another.
    let mut receipt = tx(
        json!({"kind":"reimbursement","receipt_account_id":bank,"posted_on":"2026-02-10",
        "money":money("CNY","56000"),"settlements":[
            {"expense_id":mixed,"original_money":money("USD","6000"),"receipt_minor":"42000"},
            {"expense_id":full,"original_money":money("USD","2000"),"receipt_minor":"14000"}]}),
    );
    receipt["occurred_on"] = json!("2026-02-10");
    // A receipt imported as income can be reclassified on the same transaction.
    let prior = income(
        store,
        &p,
        ledger,
        "unclassified bank receipt",
        bank,
        "CNY",
        "56000",
    )
    .await;
    let settled = revise(
        store,
        &p,
        ledger,
        "recognize reimbursement",
        prior,
        receipt.clone(),
    )
    .await;
    assert_eq!(settled["data"]["transactions"][0]["version"], 2);
    let claim = &journal(store, &p, ledger, mixed).await["data"]["reimbursement_claim"];
    assert_eq!(claim["remaining_minor"], "4000");
    assert_eq!(claim["settlements"][0]["receipt"], money("CNY", "42000"));
    assert_eq!(claim["settlements"][0]["transaction_id"], json!(prior));
    assert_eq!(
        store.reports_get(&p, before("2026-02-01")).await.unwrap()["data"],
        january["data"]
    );
    let totals = report(store, &p, ledger, "income_expense").await;
    assert_eq!(totals["data"]["totals"].as_array().unwrap().len(), 1);
    assert_eq!(totals["data"]["totals"][0]["net_expense_minor"], "2500");
    assert_eq!(totals["data"]["totals"][0]["income_minor"], "0");
    let actual = balances(store, &p, ledger).await;
    assert_eq!(actual[&card], "-14500");
    assert_eq!(actual[&bank], "56000");
    assert_eq!(
        actual[&sumi::domain::system_account_id(ledger, "reimbursable", "USD")],
        "4000"
    );

    let void = |id: Uuid, version: i64| json!({"op":"void","transaction_id":id,"expected_version":version,"reason":"correction"});
    assert!(
        apply(
            store,
            &p,
            ledger,
            "void used advance",
            json!([void(mixed, 1)])
        )
        .await
        .is_err()
    );
    assert!(
        apply(
            store,
            &p,
            ledger,
            "pay twice",
            json!([{"op":"create","transaction":receipt}])
        )
        .await
        .is_err()
    );
    let mut invalid = receipt.clone();
    invalid["movement"]["settlements"][0]["expense_id"] = json!(Uuid::new_v4());
    assert!(
        apply(
            store,
            &p,
            ledger,
            "unknown reference",
            json!([{"op":"create","transaction":invalid}])
        )
        .await
        .is_err()
    );
    let mut rest = receipt;
    rest["movement"]["money"] = money("CNY", "21000");
    rest["movement"]["settlements"] =
        json!([{"expense_id":mixed,"original_money":money("USD","3000"),"receipt_minor":"21000"}]);
    let actions = json!([{"op":"create","transaction":rest}]);
    let partial = apply(store, &p, ledger, "next payment", actions.clone())
        .await
        .unwrap();
    assert_eq!(
        partial,
        apply(store, &p, ledger, "next payment", actions)
            .await
            .unwrap()
    );
    let mut writeoff = tx(
        json!({"kind":"reimbursement_writeoff", "expense_id":mixed,"money":money("USD","1000"),"posted_on":"2026-03-01"}),
    );
    writeoff["occurred_on"] = json!("2026-03-01");
    let denied = created_id(&create(store, &p, ledger, "uncovered by employer", writeoff).await);
    assert_eq!(
        report(store, &p, ledger, "reimbursements").await["data"]["outstanding_by_currency"]["USD"],
        "0"
    );
    let march = store
        .reports_get(
            &p,
            parse(json!({"ledger_id":ledger,"report":"income_expense","from":"2026-03-01"})),
        )
        .await
        .unwrap();
    assert_eq!(march["data"]["totals"][0]["net_expense_minor"], "1000");
    let actual = balances(store, &p, ledger).await;
    assert_eq!(actual[&card], "-14500");
    assert_eq!(actual[&bank], "77000");
    assert_eq!(
        actual[&sumi::domain::system_account_id(ledger, "reimbursable", "USD")],
        "0"
    );

    // Undoing the write-off restores the receivable without moving cash.
    apply(
        store,
        &p,
        ledger,
        "reverse denial",
        json!([void(denied, 1)]),
    )
    .await
    .unwrap();
    let claim = &journal(store, &p, ledger, mixed).await["data"]["reimbursement_claim"];
    assert_eq!(claim["remaining_minor"], "1000");
    assert_eq!(claim["settlements"].as_array().unwrap().len(), 2);
}
