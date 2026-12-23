// SPDX-License-Identifier: AGPL-3.0-only
//! Who may call what (ADR-022). Every `/api/v1` request passes here: the bearer is read once,
//! `required` says which privilege the route needs, and the handler runs with the caller in
//! `auth::CALLER` (for the audit log) and in the request's extensions (for handlers that need
//! the user, such as preferences).
//!
//! `required` is the one table of route → privilege. A write route it does not name needs
//! `edit_ledger`: a new route is guarded before anyone remembers to list it.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, Method},
    middleware::Next,
    response::{IntoResponse, Response},
};
use uuid::Uuid;

use super::{ApiError, AppState};
use crate::auth::{self, Caller, Privilege, Role, TokenAccess, TokenSurface, TokenUse, CALLER};

const PREFIX: &str = "/api/v1";

/// What a route needs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Open without signing in.
    Public,
    /// A privilege, from a session or a token.
    Privilege(Privilege),
    /// Both privileges at once (upgrading Census: its settings, and who controls the host).
    Both(Privilege, Privilege),
    /// A signed-in browser session; a token is refused (your own password, preferences).
    Session,
}

/// The privilege `method path` needs. `path` is the part after `/api/v1`.
pub(crate) fn required(method: &Method, path: &str) -> Need {
    let read = matches!(*method, Method::GET | Method::HEAD);
    // The area itself, a path below it, or a format of it (`/audit.csv`).
    let under = |p: &str| {
        path == p || path.starts_with(&format!("{p}/")) || path.starts_with(&format!("{p}."))
    };
    // Signing in and out, and what the sign-in screen needs to draw.
    if path == "/about"
        || path == "/openapi.json"
        || (path == "/session" && *method == Method::POST)
        || (path == "/session" && *method == Method::DELETE)
        || path == "/session/options"
        || under("/session/oidc")
    {
        return Need::Public;
    }
    if under("/session") && path != "/session" {
        return Need::Session;
    }
    use Privilege as P;
    if !read && under("/system") {
        return Need::Both(P::ManageSettings, P::ManageAccess);
    }
    let p = if read {
        if under("/audit") {
            P::ReadAudit
        } else if under("/users") || under("/api-tokens") || under("/settings/authentication") {
            P::ManageAccess
        } else if under("/export") || under("/system/upgrade") {
            P::ManageSettings
        } else {
            P::Read
        }
    } else if under("/sources") {
        P::ManageSources
    } else if under("/contracts") {
        P::EditContracts
    } else if under("/users") || under("/api-tokens") || under("/settings/authentication") {
        P::ManageAccess
    } else if under("/settings") || under("/custom-fields") {
        P::ManageSettings
    } else if under("/review-items") {
        P::DecideReview
    } else {
        P::EditLedger
    };
    Need::Privilege(p)
}

/// The bearer of a request, if it has one worth looking up.
pub(crate) fn bearer(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let t = v.strip_prefix("Bearer ")?.trim();
    auth::is_well_formed(t).then(|| t.to_owned())
}

#[derive(sqlx::FromRow)]
struct Row {
    user_id: Uuid,
    username: String,
    role: String,
    token_id: Option<Uuid>,
    token_name: Option<String>,
    token_access: Option<String>,
}

/// The caller a bearer stands for, or `None` if it signs no one in. An API token counts only on
/// the surfaces it names; a session is good on both.
pub(crate) async fn resolve(
    pool: &sqlx::PgPool,
    bearer: &str,
    surface: TokenSurface,
) -> Result<Option<Caller>, ApiError> {
    let hash = auth::token_hash(bearer);
    let row: Option<Row> = if bearer.starts_with(auth::API_TOKEN_PREFIX) {
        let row: Option<Row> = sqlx::query_as(
            "SELECT u.id AS user_id, u.username, u.role, t.id AS token_id, t.name AS token_name, \
                    t.access AS token_access \
             FROM api_tokens t JOIN users u ON u.id = t.owner_user_id \
             WHERE t.token_hash = $1 AND $2 = ANY(t.surfaces) \
               AND t.revoked_at IS NULL AND u.enabled \
               AND (t.expires_at IS NULL OR t.expires_at > now())",
        )
        .bind(&hash)
        .bind(surface.as_str())
        .fetch_optional(pool)
        .await?;
        if let Some(r) = &row {
            // Best effort, once a minute at most.
            let _ = sqlx::query(
                "UPDATE api_tokens SET last_used_at = now() WHERE id = $1 \
                   AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
            )
            .bind(r.token_id)
            .execute(pool)
            .await;
        }
        row
    } else {
        // The idle limit is the Authentication setting; 24 hours is the longest any session lives.
        sqlx::query_as(
            "UPDATE sessions s SET last_seen = now() FROM users u \
             WHERE s.token_hash = $1 AND u.id = s.user_id AND u.enabled \
               AND s.created_at > now() - interval '24 hours' \
               AND s.last_seen > now() - make_interval(hours => COALESCE( \
                   (SELECT (value->>'idle_hours')::int FROM settings WHERE key = 'authentication'), 8)) \
             RETURNING u.id AS user_id, u.username, u.role, NULL::uuid AS token_id, \
                       NULL::text AS token_name, NULL::text AS token_access",
        )
        .bind(&hash)
        .fetch_optional(pool)
        .await?
    };
    Ok(row.and_then(|r| {
        let token = match (r.token_id, r.token_name, r.token_access.as_deref()) {
            (Some(_), Some(name), Some(a)) => Some(TokenUse {
                name,
                access: TokenAccess::parse(a)?,
            }),
            _ => None,
        };
        Some(Caller {
            user_id: r.user_id,
            username: r.username,
            role: Role::parse(&r.role)?,
            token,
        })
    }))
}

/// Whether `caller` may do what `need` asks: the one decision, for the REST API and the MCP server.
pub(crate) fn permits(need: &Need, caller: Option<&Caller>) -> Result<(), ApiError> {
    let ok = match (need, caller) {
        (Need::Public, _) => true,
        (_, None) => return Err(ApiError::Unauthenticated),
        (Need::Session, Some(c)) => c.token.is_none(),
        (Need::Privilege(p), Some(c)) => c.can(*p),
        (Need::Both(a, b), Some(c)) => c.can(*a) && c.can(*b),
    };
    if ok {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

pub(crate) async fn guard(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(path) = req.uri().path().strip_prefix(PREFIX).map(str::to_owned) else {
        // The probes (`/healthz`, `/readyz`) are not the API.
        return next.run(req).await;
    };
    let need = required(req.method(), &path);
    let caller = match bearer(req.headers()) {
        Some(b) => match resolve(&st.pool, &b, TokenSurface::Rest).await {
            Ok(c) => c,
            Err(e) => return e.into_response(),
        },
        None => None,
    };
    if let Err(e) = permits(&need, caller.as_ref()) {
        return e.into_response();
    }
    match caller {
        Some(c) => {
            req.extensions_mut().insert(c.clone());
            CALLER.scope(c, next.run(req)).await
        }
        None => next.run(req).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_need_read_and_writes_need_the_privilege_of_their_area() {
        let g = Method::GET;
        let w = Method::POST;
        let p = Need::Privilege;
        assert_eq!(required(&g, "/about"), Need::Public);
        assert_eq!(required(&g, "/openapi.json"), Need::Public);
        assert_eq!(required(&w, "/session"), Need::Public);
        assert_eq!(required(&g, "/session/options"), Need::Public);
        assert_eq!(required(&w, "/session/oidc/callback"), Need::Public);
        assert_eq!(required(&g, "/session"), p(Privilege::Read));
        assert_eq!(
            required(&Method::PATCH, "/session/preferences"),
            Need::Session
        );
        assert_eq!(required(&g, "/cis"), p(Privilege::Read));
        assert_eq!(required(&w, "/cis"), p(Privilege::EditLedger));
        assert_eq!(required(&w, "/sources/x/runs"), p(Privilege::ManageSources));
        assert_eq!(
            required(&Method::PATCH, "/contracts/x"),
            p(Privilege::EditContracts)
        );
        assert_eq!(required(&g, "/users"), p(Privilege::ManageAccess));
        assert_eq!(
            required(&g, "/settings/authentication"),
            p(Privilege::ManageAccess)
        );
        assert_eq!(
            required(&Method::PUT, "/settings/authentication"),
            p(Privilege::ManageAccess)
        );
        assert_eq!(required(&g, "/settings/intake"), p(Privilege::Read));
        assert_eq!(
            required(&Method::PUT, "/settings/intake"),
            p(Privilege::ManageSettings)
        );
        assert_eq!(required(&w, "/custom-fields"), p(Privilege::ManageSettings));
        assert_eq!(required(&g, "/audit"), p(Privilege::ReadAudit));
        assert_eq!(required(&g, "/audit.csv"), p(Privilege::ReadAudit));
        assert_eq!(required(&g, "/export/ledger"), p(Privilege::ManageSettings));
        assert_eq!(
            required(&g, "/system/upgrade"),
            p(Privilege::ManageSettings)
        );
        for (m, path) in [
            (&Method::PUT, "/system/upgrade/settings"),
            (&Method::POST, "/system/upgrade/check"),
            (&Method::POST, "/system/upgrade"),
        ] {
            assert_eq!(
                required(m, path),
                Need::Both(Privilege::ManageSettings, Privilege::ManageAccess)
            );
        }
        // A route nobody listed is still guarded as a ledger write.
        assert_eq!(
            required(&Method::DELETE, "/something-new"),
            p(Privilege::EditLedger)
        );
        // A look-alike prefix is not the area.
        assert_eq!(required(&w, "/sourcesx"), p(Privilege::EditLedger));
    }
}
