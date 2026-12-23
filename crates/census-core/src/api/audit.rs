// SPDX-License-Identifier: AGPL-3.0-only
//! `GET /audit` (ADR-022, Settings › Access › Audit log): every write, who made it and how,
//! newest first, filtered on the server. `GET /audit.csv` is the same rows as CSV. Both need
//! `read_audit`. The log has no write path of its own: rows come from the writes they record.

use axum::{
    extract::{Query, State},
    http::header,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::no_nul;
use super::{ApiError, AppState};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, csv))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/audit", get(list))
        .route("/audit.csv", get(csv))
}

const PAGE: i64 = 100;
/// How many rows the CSV reads at a time.
const CSV_PAGE: i64 = 5_000;
const ACTIONS: [&str; 5] = ["create", "update", "delete", "sign_in", "revoke"];

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Filter {
    /// Words in who, what, or the row's name.
    q: Option<String>,
    action: Option<String>,
    /// Only entries at or after this (RFC 3339).
    since: Option<String>,
    /// The page after this entry id (newest first).
    before: Option<Uuid>,
}

#[derive(Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = AuditEntry)]
struct Entry {
    id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
    actor: String,
    via: Option<String>,
    entity: String,
    entity_id: Uuid,
    action: String,
    /// What the entry is about, by name, when the row has one.
    label: Option<String>,
    before: Option<Value>,
    after: Value,
}

#[derive(Serialize, utoipa::ToSchema)]
struct AuditPage {
    items: Vec<Entry>,
    /// Pass as `before` for the next page; null on the last one.
    next: Option<Uuid>,
}

fn parse_since(s: Option<&str>) -> Result<Option<OffsetDateTime>, ApiError> {
    s.filter(|s| !s.is_empty())
        .map(|s| {
            OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
                .map_err(|_| ApiError::invalid_field("invalid_value", "since"))
        })
        .transpose()
}

/// The name of what an entry is about: from the row after, else (a deletion) from the row before.
/// A deleted place is one level down, beside its aliases.
const LABEL: &str = "COALESCE(after->>'name', after->>'display_name', after->>'label', \
     after->>'cidr', after->>'address', before->>'name', before->>'display_name', \
     before->>'label', before->>'cidr', before->>'address', before->'place'->>'name')";

async fn rows(st: &AppState, f: &Filter, limit: i64) -> Result<Vec<Entry>, ApiError> {
    if let Some(a) = f.action.as_deref().filter(|a| !a.is_empty()) {
        if !ACTIONS.contains(&a) {
            return Err(ApiError::invalid_field("invalid_value", "action"));
        }
    }
    let since = parse_since(f.since.as_deref())?;
    no_nul(f.q.as_deref(), "q")?;
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| {
                format!(
                    "%{}%",
                    q.replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                )
            });
    // The search looks at the very name the list shows.
    let rows: Vec<Entry> = sqlx::query_as(&format!(
        "SELECT id, at, actor, via, entity, entity_id, action, {LABEL} AS label, before, after \
         FROM audit_log \
         WHERE ($1::text IS NULL OR action = $1) \
           AND ($2::timestamptz IS NULL OR at >= $2) \
           AND ($3::text IS NULL OR actor ILIKE $3 OR entity ILIKE $3 \
                OR {LABEL} ILIKE $3) \
           AND ($4::uuid IS NULL OR (at, id) < (SELECT at, id FROM audit_log WHERE id = $4)) \
         ORDER BY at DESC, id DESC LIMIT $5"
    ))
    .bind(f.action.as_deref().filter(|a| !a.is_empty()))
    .bind(since)
    .bind(q)
    .bind(f.before)
    .bind(limit)
    .fetch_all(&st.pool)
    .await?;
    Ok(rows)
}

#[utoipa::path(
    get, path = "/api/v1/audit", tag = "audit",
    summary = "The audit log, newest first",
    params(Filter),
    responses(
        (status = 200, description = "OK", body = AuditPage),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(
    State(st): State<AppState>,
    Query(f): Query<Filter>,
) -> Result<Json<AuditPage>, ApiError> {
    let items = rows(&st, &f, PAGE + 1).await?;
    let more = items.len() as i64 > PAGE;
    let items: Vec<Entry> = items.into_iter().take(PAGE as usize).collect();
    let next = more.then(|| items.last().map(|e| e.id)).flatten();
    Ok(Json(AuditPage { items, next }))
}

/// One CSV field, quoted when it has to be, and never read as a formula by a spreadsheet.
fn cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

#[utoipa::path(
    get, path = "/api/v1/audit.csv", tag = "audit",
    summary = "The audit log as CSV",
    params(Filter),
    responses(
        (status = 200, description = "OK", content_type = "text/csv", body = String),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn csv(
    State(st): State<AppState>,
    Query(mut f): Query<Filter>,
) -> Result<impl IntoResponse, ApiError> {
    let mut out = String::from("at,actor,via,action,entity,entity_id,label\r\n");
    loop {
        let items = rows(&st, &f, CSV_PAGE).await?;
        let full = items.len() as i64 == CSV_PAGE;
        f.before = items.last().map(|e| e.id);
        for e in items {
            let at =
                e.at.format(&time::format_description::well_known::Rfc3339)
                    .unwrap_or_default();
            let line = [
                at,
                e.actor,
                e.via.unwrap_or_default(),
                e.action,
                e.entity,
                e.entity_id.to_string(),
                e.label.unwrap_or_default(),
            ]
            .iter()
            .map(|c| cell(c))
            .collect::<Vec<_>>()
            .join(",");
            out.push_str(&line);
            out.push_str("\r\n");
        }
        if !full {
            break;
        }
    }
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"census-audit.csv\"",
            ),
        ],
        out,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_csv_cell_is_quoted_and_never_a_formula() {
        assert_eq!(cell("plain"), "plain");
        assert_eq!(cell("a,b"), "\"a,b\"");
        assert_eq!(cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(cell("=SUM(A1)"), "'=SUM(A1)");
    }
}
