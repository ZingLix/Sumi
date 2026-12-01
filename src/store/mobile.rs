use super::*;
use crate::rest::TransactionQuery;

#[derive(Serialize, Deserialize)]
struct TransactionCursor {
    revision: i64,
    filter: String,
    date: Option<NaiveDate>,
    id: Uuid,
}

impl Store {
    pub async fn mobile_bootstrap(&self, p: &Principal) -> Result<Value> {
        let ledger_id = self.initialize_ledger(p).await?;
        let mut s = self.session(p, ledger_id, false).await?;
        let ledger: Value = sqlx::query_scalar("SELECT jsonb_build_object('id',id,'reporting_currency',reporting_currency,'timezone',timezone) FROM ledgers WHERE id=$1")
            .bind(ledger_id).fetch_one(&mut *s.tx).await?;
        let accounts = s.accounts().await?;
        let response = envelope(
            json!({"ledger":ledger,"accounts":accounts.values().collect::<Vec<_>>(),
            "preferences":s.preferences_snapshot().await?,"currencies":CURRENCIES.iter().map(|(code,precision)|json!({"code":code,"precision":precision})).collect::<Vec<_>>(),"read_only":true}),
            s.revision,
        );
        s.tx.commit().await?;
        Ok(response)
    }

    pub async fn mobile_transactions(
        &self,
        p: &Principal,
        mut q: TransactionQuery,
    ) -> Result<Value> {
        let mut s = self.session(p, p.ledger_id(), false).await?;
        require(
            q.from.zip(q.before).is_none_or(|(a, b)| a < b),
            "Date range must be [from,before)",
        )?;
        let limit = q.limit.unwrap_or(50);
        require((1..=100).contains(&limit), "Page limit must be 1..100")?;
        if let Some(currency) = &q.currency {
            currency_precision(currency)?;
        }
        if let Some(kind) = &q.kind {
            require(
                [
                    "expense",
                    "income",
                    "transfer",
                    "refund",
                    "reimbursement",
                    "reimbursement_writeoff",
                    "opening",
                    "unresolved_movement",
                ]
                .contains(&kind.as_str()),
                "Invalid transaction kind",
            )?;
        }
        q.q = q.q.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        require(
            q.q.as_ref().is_none_or(|v| v.len() <= 200),
            "Search text must be at most 200 bytes",
        )?;
        let filter = hash(&(
            p.ledger_id(),
            q.from,
            q.before,
            q.account_id,
            &q.currency,
            &q.kind,
            &q.q,
            q.include_voided,
        ))?;
        let cursor = q
            .cursor
            .as_deref()
            .map(|value| -> Result<TransactionCursor> {
                require(value.len() <= 1024, "Invalid cursor")?;
                let c: TransactionCursor = serde_json::from_str(value)?;
                if c.revision != s.revision {
                    return Err(Error::CursorStale);
                }
                require(c.filter == filter, "Cursor belongs to different query")?;
                Ok(c)
            })
            .transpose()?;
        // Filter, order and limit in PostgreSQL; expensive evidence checks run only for this page.
        let rows = sqlx::query(r#"
            SELECT t.id,t.current_version,t.state,v.data FROM transactions t
            JOIN transaction_versions v ON v.ledger_id=t.ledger_id AND v.transaction_id=t.id AND v.version=t.current_version
            WHERE t.ledger_id=$1 AND ($2 OR t.state='posted')
              AND ($3::date IS NULL OR (v.data->>'occurred_on')::date >= $3)
              AND ($4::date IS NULL OR (v.data->>'occurred_on')::date < $4)
              AND ($5::text IS NULL OR v.data->'movement'->>'kind'=$5)
              AND ($6::text IS NULL OR position(lower($6) in lower(concat_ws(' ',v.data->>'merchant',v.data->>'normalized_merchant',v.data->>'description',v.data->>'review_note')))>0)
              AND ($7::text IS NULL OR $7 IN (v.data->'movement'->>'account_id',v.data->'movement'->>'payment_account_id',v.data->'movement'->>'receipt_account_id')
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(v.data->'fees') f WHERE f->>'payment_account_id'=$7))
              AND ($8::text IS NULL OR $8 IN (v.data->'movement'->'money'->>'currency',v.data->'movement'->'from_money'->>'currency',v.data->'movement'->'to_money'->>'currency',v.data->'movement'->'original_money'->>'currency')
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(v.data->'movement'->'settlements') part WHERE part->'original_money'->>'currency'=$8)
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(v.data->'fees') f WHERE f->'money'->>'currency'=$8))
              AND (NOT $9 OR ($10::date IS NOT NULL AND ((v.data->>'occurred_on')::date<$10 OR v.data->>'occurred_on' IS NULL OR ((v.data->>'occurred_on')::date=$10 AND t.id<$11)))
                   OR ($10::date IS NULL AND v.data->>'occurred_on' IS NULL AND t.id<$11))
            ORDER BY (v.data->>'occurred_on')::date DESC NULLS LAST,t.id DESC LIMIT $12
        "#).bind(s.ledger_id).bind(q.include_voided).bind(q.from).bind(q.before).bind(&q.kind).bind(&q.q)
            .bind(q.account_id.map(|id|id.to_string())).bind(&q.currency).bind(cursor.is_some())
            .bind(cursor.as_ref().and_then(|c|c.date)).bind(cursor.as_ref().map(|c|c.id)).bind(i64::from(limit)+1)
            .fetch_all(&mut *s.tx).await?;
        let has_more = rows.len() > limit as usize;
        let mut items = vec![];
        let mut next_cursor = None;
        for row in rows.into_iter().take(limit as usize) {
            let t = current_row(row)?;
            if has_more {
                next_cursor = Some(serde_json::to_string(&TransactionCursor {
                    revision: s.revision,
                    filter: filter.clone(),
                    date: t.transaction.occurred_on,
                    id: t.id,
                })?);
            }
            items.push(json!({"id":t.id,"version":t.version,"state":t.state,"transaction":t.transaction,"quality_flags":s.transaction_quality(&t).await?}));
        }
        let response = envelope(
            json!({"items":items,"next_cursor":next_cursor,"order":"occurred_on_desc_nulls_last,id_desc"}),
            s.revision,
        );
        s.tx.commit().await?;
        Ok(response)
    }

    pub async fn mobile_transaction(&self, p: &Principal, id: Uuid) -> Result<Value> {
        let mut s = self.session(p, p.ledger_id(), false).await?;
        let mut data = s.transaction_detail(id).await?;
        let sources: Vec<Value> = sqlx::query_scalar(r#"
            SELECT jsonb_build_object('id',e.id,'observation_id',e.observation_id,'observation_version',e.observation_version,
                'source_version_id',v.source_version_id,'source_id',src.id,'provider',src.provider,'external_id',src.external_id,
                'record_locator',v.record_locator,'capture_kind',sv.capture_kind,'active',e.closed_revision IS NULL,
                'needs_review',e.observation_version<>o.current_version OR v.source_version_id<>src.current_version_id)
            FROM evidence_links e
            JOIN observations o ON o.ledger_id=e.ledger_id AND o.id=e.observation_id
            JOIN observation_versions v ON v.ledger_id=e.ledger_id AND v.observation_id=e.observation_id AND v.version=e.observation_version
            JOIN sources src ON src.ledger_id=o.ledger_id AND src.id=o.source_id
            JOIN source_versions sv ON sv.ledger_id=v.ledger_id AND sv.id=v.source_version_id
            WHERE e.ledger_id=$1 AND e.transaction_id=$2 ORDER BY e.closed_revision NULLS FIRST,e.id
        "#).bind(s.ledger_id).bind(id).fetch_all(&mut *s.tx).await?;
        data["sources"] = json!(sources);
        let response = envelope(data, s.revision);
        s.tx.commit().await?;
        Ok(response)
    }
}
