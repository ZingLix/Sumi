use super::*;

#[derive(Serialize)]
pub(super) struct Claim {
    expense_id: Uuid,
    posted_on: NaiveDate,
    payment_account_id: Option<Uuid>,
    merchant: Option<String>,
    description: String,
    original: Money,
    remaining_minor: Amount,
    settlements: Vec<SettlementRecord>,
}

#[derive(Serialize)]
struct SettlementRecord {
    transaction_id: Uuid,
    posted_on: NaiveDate,
    original_minor: Amount,
    /// None for an amount the user has confirmed they will personally absorb.
    receipt: Option<Money>,
}

impl Session {
    /// Both reporting and final-state validation use the same ledger-scoped positions.
    pub(super) async fn reimbursement_claims(
        &mut self,
        before: Option<NaiveDate>,
    ) -> Result<BTreeMap<Uuid, Claim>> {
        let rows = sqlx::query(
            "SELECT t.id,t.current_version,t.state,v.data FROM transactions t
             JOIN transaction_versions v ON (v.ledger_id,v.transaction_id,v.version)=(t.ledger_id,t.id,t.current_version)
             WHERE t.ledger_id=$1 AND t.state='posted'
             AND (v.data->'movement' ? 'reimbursable_minor' OR v.data->'movement'->>'kind' IN ('reimbursement','reimbursement_writeoff'))
             AND ($2::date IS NULL OR (v.data->'movement'->>'posted_on')::date < $2)
             ORDER BY (v.data->'movement'->>'posted_on')::date,t.id"
        ).bind(self.ledger_id).bind(before).fetch_all(&mut *self.tx).await?;
        let mut claims = BTreeMap::new();
        let mut settlements = vec![];
        for row in rows {
            let t = current_row(row)?;
            match t.transaction.movement {
                Movement::Expense {
                    money,
                    reimbursable_minor: Some(amount),
                    posted_on,
                    payment_account_id,
                } => {
                    claims.insert(
                        t.id,
                        Claim {
                            expense_id: t.id,
                            posted_on,
                            payment_account_id,
                            merchant: t.transaction.merchant,
                            description: t.transaction.description,
                            original: Money {
                                currency: money.currency,
                                amount_minor: amount,
                            },
                            remaining_minor: amount,
                            settlements: vec![],
                        },
                    );
                }
                Movement::Reimbursement {
                    money,
                    posted_on,
                    settlements: parts,
                    ..
                } => {
                    for part in parts {
                        let receipt = Money {
                            currency: money.currency.clone(),
                            amount_minor: part.receipt_minor,
                        };
                        settlements.push((
                            part.expense_id,
                            part.original_money,
                            t.id,
                            posted_on,
                            Some(receipt),
                        ));
                    }
                }
                Movement::ReimbursementWriteoff {
                    expense_id,
                    money,
                    posted_on,
                } => {
                    settlements.push((expense_id, money, t.id, posted_on, None));
                }
                _ => {}
            }
        }
        for (expense_id, original, transaction_id, posted_on, receipt) in settlements {
            let claim = claims.get_mut(&expense_id);
            let Some(claim) = claim.filter(|c| {
                c.original.currency == original.currency
                    && c.posted_on <= posted_on
                    && c.remaining_minor >= original.amount_minor
            }) else {
                return Err(Error::Rule {
                    code: "REIMBURSEMENT_CONFLICT",
                    message: "Settlement requires an active advance, its original currency, a valid posting date and sufficient remaining principal".into(),
                    entities: json!({ "expense_id":expense_id,"transaction_id":transaction_id }),
                });
            };
            claim.remaining_minor = claim
                .remaining_minor
                .checked_add(original.amount_minor.checked_neg()?)?;
            claim.settlements.push(SettlementRecord {
                transaction_id,
                posted_on,
                original_minor: original.amount_minor,
                receipt,
            });
        }
        Ok(claims)
    }

    pub(super) async fn reimbursement_report(&mut self, r: &ReportsGet) -> Result<Value> {
        require(
            r.from.is_none()
                && r.category_id.is_none()
                && r.tag_id.is_none()
                && r.display_currency.is_none()
                && r.merchant.is_none(),
            "Reimbursements accept before, original currency and payment account filters",
        )?;
        let claims: Vec<_> = self
            .reimbursement_claims(r.before)
            .await?
            .into_values()
            .filter(|c| {
                r.currency
                    .as_ref()
                    .is_none_or(|v| *v == c.original.currency)
                    && r.account_id.is_none_or(|a| c.payment_account_id == Some(a))
            })
            .collect();
        let mut outstanding = BTreeMap::<String, Amount>::new();
        for claim in &claims {
            let total = outstanding
                .entry(claim.original.currency.clone())
                .or_default();
            *total = total.checked_add(claim.remaining_minor)?;
        }
        Ok(
            json!({"date_basis":"posting date; before exclusive","claims":claims,"outstanding_by_currency":outstanding}),
        )
    }
}
