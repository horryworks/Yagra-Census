// SPDX-License-Identifier: AGPL-3.0-only
//! Which source fills a record (ADR-019). A record whose link is not gone belongs to that source:
//! the fields it owns are not a person's to write (ADR-003), and the record is not a person's to
//! delete. A record with no link, or whose source no longer sends it, is the ledger's.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::{Executor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::ApiError;

/// The kinds of record a source may fill, as `record_links.entity` holds them.
pub(crate) const PLACE: &str = "place";
pub(crate) const PREFIX: &str = "prefix";
pub(crate) const IP_ADDRESS: &str = "ip_address";
pub(crate) const CONTRACT: &str = "contract";
pub(crate) const PERSON: &str = "person";

/// The source behind a record, as the screen shows it ("◉ NetBox · 2 h ago").
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = RecordSource)]
pub(crate) struct SourceRef {
    #[sqlx(rename = "source_id")]
    pub(crate) id: Uuid,
    pub(crate) name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) last_seen: OffsetDateTime,
    /// Set once the source stopped sending it: the record is the ledger's again.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) gone_at: Option<OffsetDateTime>,
}

#[derive(sqlx::FromRow)]
struct Row {
    entity_id: Uuid,
    #[sqlx(flatten)]
    source: SourceRef,
}

/// Every record of `entity` that a source fills, by its Census id.
pub(crate) async fn sources_of<'e, E: Executor<'e, Database = Postgres>>(
    db: E,
    entity: &str,
) -> Result<HashMap<Uuid, SourceRef>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT l.entity_id, l.source_id, s.name, l.last_seen, l.gone_at \
         FROM record_links l JOIN sources s ON s.id = l.source_id WHERE l.entity = $1",
    )
    .bind(entity)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (r.entity_id, r.source)).collect())
}

/// The source of one record, if any.
pub(crate) async fn source_of<'e, E: Executor<'e, Database = Postgres>>(
    db: E,
    entity: &str,
    id: Uuid,
) -> Result<Option<SourceRef>, ApiError> {
    let row: Option<SourceRef> = sqlx::query_as(
        "SELECT l.source_id, s.name, l.last_seen, l.gone_at \
         FROM record_links l JOIN sources s ON s.id = l.source_id \
         WHERE l.entity = $1 AND l.entity_id = $2",
    )
    .bind(entity)
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

/// Whether a source still fills this record.
pub(crate) async fn is_owned<'e, E: Executor<'e, Database = Postgres>>(
    db: E,
    entity: &str,
    id: Uuid,
) -> Result<bool, ApiError> {
    Ok(source_of(db, entity, id)
        .await?
        .is_some_and(|s| s.gone_at.is_none()))
}

/// The refusal for a write to a field its source owns.
pub(crate) fn refused(field: &str) -> ApiError {
    ApiError::invalid_field("owned_by_source", field)
}
