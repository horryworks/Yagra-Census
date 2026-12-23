// SPDX-License-Identifier: AGPL-3.0-only
//! Who is asking (ADR-022, a smaller copy of Yagra ADR-010/014/028).
//!
//! - Roles and what each may do: the one table, here; the WebUI reads it from `GET /roles`.
//! - The caller of the request being served, for the audit log (`CALLER`).
//! - Password hashing, session and API tokens, the sign-in throttle, the first admin.
//!
//! The HTTP side (which route needs which privilege, reading the bearer) is `api/guard.rs`.

pub(crate) mod oidc;

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use argon2::password_hash::{rand_core::OsRng, PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

/// A role. The order is "how much it can do" for picking the strongest of several IdP groups:
/// Finance sits below Editor because it edits only contracts.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    Viewer,
    Finance,
    Editor,
    Admin,
}

impl Role {
    pub(crate) const ALL: [Role; 4] = [Role::Admin, Role::Editor, Role::Finance, Role::Viewer];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Editor => "editor",
            Role::Finance => "finance",
            Role::Viewer => "viewer",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// The role × privilege table (ADR-022). The only copy: the WebUI asks `GET /roles`.
    pub(crate) fn grants(self, p: Privilege) -> bool {
        use Privilege as P;
        match self {
            Role::Admin => true,
            Role::Editor => matches!(p, P::Read | P::EditLedger | P::DecideReview),
            Role::Finance => matches!(p, P::Read | P::EditContracts | P::SeeAmounts | P::ReadAudit),
            Role::Viewer => matches!(p, P::Read),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Privilege {
    Read,
    EditLedger,
    DecideReview,
    EditContracts,
    SeeAmounts,
    ManageSources,
    ManageSettings,
    ManageAccess,
    ReadAudit,
}

impl Privilege {
    pub(crate) const ALL: [Privilege; 9] = [
        Privilege::Read,
        Privilege::EditLedger,
        Privilege::DecideReview,
        Privilege::EditContracts,
        Privilege::SeeAmounts,
        Privilege::ManageSources,
        Privilege::ManageSettings,
        Privilege::ManageAccess,
        Privilege::ReadAudit,
    ];
}

/// What an API token may do, on top of its owner's role (which still caps it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TokenAccess {
    Read,
    Write,
}

impl TokenAccess {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            TokenAccess::Read => "read",
            TokenAccess::Write => "write",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<TokenAccess> {
        match s {
            "read" => Some(TokenAccess::Read),
            "write" => Some(TokenAccess::Write),
            _ => None,
        }
    }

    /// Settings, sign-in and sources are never a token's to change, whoever owns it.
    pub(crate) fn allows(self, p: Privilege) -> bool {
        use Privilege as P;
        match self {
            TokenAccess::Read => matches!(p, P::Read),
            TokenAccess::Write => {
                matches!(
                    p,
                    P::Read | P::EditLedger | P::DecideReview | P::EditContracts
                )
            }
        }
    }
}

/// Where an API token may be presented (ADR-029). A token names its surfaces, so one made for a
/// script never opens the MCP server, nor one made for an assistant the REST API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TokenSurface {
    Rest,
    Mcp,
}

impl TokenSurface {
    pub(crate) const ALL: [TokenSurface; 2] = [TokenSurface::Rest, TokenSurface::Mcp];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            TokenSurface::Rest => "rest",
            TokenSurface::Mcp => "mcp",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<TokenSurface> {
        TokenSurface::ALL.into_iter().find(|x| x.as_str() == s)
    }
}

/// The API token a request came with.
#[derive(Debug, Clone)]
pub(crate) struct TokenUse {
    pub(crate) name: String,
    pub(crate) access: TokenAccess,
}

/// The one asking: a signed-in user, or a user's API token.
#[derive(Debug, Clone)]
pub(crate) struct Caller {
    pub(crate) user_id: Uuid,
    pub(crate) username: String,
    pub(crate) role: Role,
    pub(crate) token: Option<TokenUse>,
}

impl Caller {
    pub(crate) fn can(&self, p: Privilege) -> bool {
        self.role.grants(p) && self.token.as_ref().is_none_or(|t| t.access.allows(p))
    }

    /// The name the audit log keeps: the user, or "owner (token:name)" (as in Yagra).
    pub(crate) fn actor(&self) -> String {
        match &self.token {
            None => self.username.clone(),
            Some(t) => format!("{} (token:{})", self.username, t.name),
        }
    }

    pub(crate) fn via(&self) -> &'static str {
        if self.token.is_some() {
            "api_token"
        } else {
            "webui"
        }
    }
}

tokio::task_local! {
    /// The caller of the request being served. The guard sets it around the handler, so the
    /// audit log can name who wrote without every handler passing it along.
    pub(crate) static CALLER: Caller;
}

/// Who the current request is, for the audit log: the caller, or `system` outside a request
/// (start-up, the scheduler).
pub(crate) fn current_actor() -> (String, &'static str) {
    CALLER
        .try_with(|c| (c.actor(), c.via()))
        .unwrap_or_else(|_| ("system".to_owned(), "system"))
}

// --- Passwords ---

/// The longest name a local account can have.
pub(crate) const USERNAME_MAX_CHARS: usize = 64;
pub(crate) const PASSWORD_MIN_CHARS: usize = 12;
pub(crate) const PASSWORD_MAX_CHARS: usize = 256;

pub(crate) fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing a password: {e}"))
}

/// Whether `password` matches `phc`. `None` (an unknown user, or one with no local password)
/// still runs a full Argon2 check against a fixed hash, so the answer takes the same time.
pub(crate) fn verify_password(password: &str, phc: Option<&str>) -> bool {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let dummy = DUMMY.get_or_init(|| hash_password("census-timing-equaliser").unwrap_or_default());
    let (hash, real) = match phc {
        Some(h) => (h, true),
        None => (dummy.as_str(), false),
    };
    let ok = PasswordHash::new(hash)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false);
    ok && real
}

/// How many passwords are checked at once: half the processors, 4 at most. One check takes a
/// processor for its whole time and 19 MB, so without a limit a stream of sign-ins would leave
/// nothing for the rest of the API (ADR-030).
fn check_slots() -> &'static Arc<Semaphore> {
    static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SLOTS.get_or_init(|| {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        Arc::new(Semaphore::new((cpus / 2).clamp(1, 4)))
    })
}

/// How long a sign-in waits for its turn to be checked.
const CHECK_WAIT: Duration = Duration::from_secs(10);

/// One password check's turn, held from before the attempt is counted: a request that gave up
/// waiting has guessed nothing, and must not count as a failure.
pub(crate) struct CheckTurn {
    _permit: OwnedSemaphorePermit,
    _place: Place,
}

/// How many checks one address may have waiting or running, whatever names it gives: so that one
/// machine cannot fill the queue for everyone else.
const MAX_PLACES: usize = 16;

fn places() -> &'static Mutex<HashMap<String, usize>> {
    static PLACES: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    PLACES.get_or_init(Mutex::default)
}

/// A client's place in the queue, given back when dropped.
struct Place(String);

impl Place {
    fn take(client: &str) -> Option<Self> {
        let key = crate::net::client_key(client);
        let mut map = places().lock().expect("sign-in queue mutex");
        let n = map.entry(key.clone()).or_insert(0);
        if *n >= MAX_PLACES {
            return None;
        }
        *n += 1;
        Some(Self(key))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut map = places().lock().expect("sign-in queue mutex");
        if let Some(n) = map.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.0);
            }
        }
    }
}

/// Waits for a turn; `None` when every one stays taken, or `client` is waiting for enough already.
pub(crate) async fn check_turn(client: &str) -> Option<CheckTurn> {
    let place = Place::take(client)?;
    let permit = check_slots().clone().acquire_owned();
    let permit = tokio::time::timeout(CHECK_WAIT, permit).await.ok()?.ok()?;
    Some(CheckTurn {
        _permit: permit,
        _place: place,
    })
}

impl CheckTurn {
    /// [`verify_password`] off the async threads. The turn ends when the check does, even if the
    /// caller has gone away.
    pub(crate) async fn verify(self, password: String, phc: Option<String>) -> bool {
        tokio::task::spawn_blocking(move || {
            let _turn = self;
            verify_password(&password, phc.as_deref())
        })
        .await
        .unwrap_or(false)
    }
}

// --- Tokens ---

/// A session token: 32 random bytes as 64 hex characters.
pub(crate) fn new_session_token() -> String {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    hex(&b)
}

pub(crate) const API_TOKEN_PREFIX: &str = "cat_";

/// An API token: `cat_` and 32 random bytes in base64url.
pub(crate) fn new_api_token() -> String {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    format!(
        "{API_TOKEN_PREFIX}{}",
        data_encoding::BASE64URL_NOPAD.encode(&b)
    )
}

/// What the database keeps of a token: its SHA-256, in hex.
pub(crate) fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

/// A bearer worth looking up: a session token's shape, or an API token's. Anything else is
/// refused without a query.
pub(crate) fn is_well_formed(bearer: &str) -> bool {
    if let Some(rest) = bearer.strip_prefix(API_TOKEN_PREFIX) {
        return rest.len() == 43
            && rest
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    }
    bearer.len() == 64 && bearer.bytes().all(|c| c.is_ascii_hexdigit())
}

// --- Sign-in throttle (Yagra's LoginThrottle, plus a per-name ceiling) ---
//
// Two counts, both reserved before the password is checked:
//  - per name *and client address*: five free failures, then waits that double up to 15 minutes.
//    Someone failing on purpose from one machine only slows that machine, so they cannot keep the
//    Admin out of their own (the break-glass account must stay reachable).
//  - per name, across every address: a ceiling of failures per hour, so guesses spread over many
//    machines still stop. It is high enough that one person mistyping never meets it. An address
//    that has signed in as that name before (within 30 days) is not held by the ceiling, only by
//    its own count: otherwise a few machines failing on purpose could still keep the Admin out.

/// Failures allowed from one address before it waits.
const FREE_FAILURES: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_secs(2);
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);
/// Failures one name may take in an hour from all addresses together.
const NAME_CEILING: u32 = 50;
const NAME_WINDOW: Duration = Duration::from_secs(60 * 60);
/// How long a good sign-in exempts its address from the name's ceiling.
const KNOWN_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most entries each count keeps. Anyone can add one without signing in, so there has to be
/// an end to it (ADR-030).
const MAX_ENTRIES: usize = 10_000;

/// Makes room for one more entry in a full map: a tenth goes at once, the lowest `rank` first.
fn make_room<K: Clone + Eq + Hash, V, R: Ord>(map: &mut HashMap<K, V>, rank: impl Fn(&V) -> R) {
    if map.len() < MAX_ENTRIES {
        return;
    }
    let mut all: Vec<(R, K)> = map.iter().map(|(k, v)| (rank(v), k.clone())).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, k) in all.into_iter().take(MAX_ENTRIES / 10) {
        map.remove(&k);
    }
}

struct Failures {
    count: u32,
    locked_until: Option<Instant>,
    last: Instant,
}

struct Window {
    started: Instant,
    count: u32,
}

#[derive(Default)]
struct Counts {
    /// Keyed by name and client address.
    pairs: HashMap<(String, String), Failures>,
    /// Keyed by name.
    names: HashMap<String, Window>,
    /// Name and address pairs that last signed in at the given time.
    known: HashMap<(String, String), Instant>,
}

impl Counts {
    fn wait(&self, pair: &(String, String), now: Instant) -> Option<u64> {
        let left =
            |until: Instant| (until > now).then(|| until.duration_since(now).as_secs().max(1));
        let locked = self.pairs.get(pair).and_then(|f| f.locked_until);
        if let Some(secs) = locked.and_then(left) {
            return Some(secs);
        }
        let w = self.names.get(&pair.0)?;
        if w.count < NAME_CEILING || self.known.contains_key(pair) {
            return None;
        }
        left(w.started + NAME_WINDOW)
    }
}

/// Slows down guessing a name's password. Names that do not exist are tracked the same way,
/// so the throttle says nothing about which names do.
#[derive(Default)]
pub(crate) struct Throttle {
    inner: Mutex<Counts>,
}

impl Throttle {
    fn key(name: &str) -> String {
        name.trim().to_lowercase()
    }

    /// The seconds `name` from `client` has to wait now, without counting an attempt: what is
    /// going to be refused anyway takes no place in the queue.
    pub(crate) fn waiting(&self, name: &str, client: &str, now: Instant) -> Option<u64> {
        let c = self.inner.lock().expect("throttle mutex");
        c.wait(&(Self::key(name), client.to_owned()), now)
    }

    /// Reserves one sign-in attempt for `name` from `client`: `Err(seconds)` while it has to
    /// wait. The attempt counts as a failure from the moment it is reserved, under the same lock
    /// as the check, so requests sent side by side cannot all slip past the limit before any of
    /// them fails. A good password then calls [`Throttle::succeeded`], which takes it back.
    pub(crate) fn attempt(&self, name: &str, client: &str, now: Instant) -> Result<(), u64> {
        let mut c = self.inner.lock().expect("throttle mutex");
        c.pairs
            .retain(|_, f| now.duration_since(f.last) < FORGET_AFTER);
        c.names
            .retain(|_, w| now.duration_since(w.started) < NAME_WINDOW);
        c.known.retain(|_, at| now.duration_since(*at) < KNOWN_FOR);
        let pair = (Self::key(name), client.to_owned());
        if let Some(secs) = c.wait(&pair, now) {
            return Err(secs);
        }
        let name = pair.0.clone();
        // The fewest failures go first: a flood of made-up names has one each, and must not push
        // out the name someone is really guessing at.
        if !c.names.contains_key(&name) {
            make_room(&mut c.names, |w| (w.count, w.started));
        }
        if !c.pairs.contains_key(&pair) {
            make_room(&mut c.pairs, |f| (f.count, f.last));
        }
        c.names
            .entry(name)
            .or_insert(Window {
                started: now,
                count: 0,
            })
            .count += 1;
        let f = c.pairs.entry(pair).or_insert(Failures {
            count: 0,
            locked_until: None,
            last: now,
        });
        f.count += 1;
        f.last = now;
        if f.count > FREE_FAILURES {
            let doublings = (f.count - FREE_FAILURES - 1).min(20);
            let wait = FIRST_WAIT.saturating_mul(1 << doublings).min(MAX_WAIT);
            f.locked_until = Some(now + wait);
        }
        Ok(())
    }

    /// The password was right: forgets this address's failures and takes the reserved attempt
    /// back off the name's hourly count.
    pub(crate) fn succeeded(&self, name: &str, client: &str) {
        let mut c = self.inner.lock().expect("throttle mutex");
        let name = Self::key(name);
        let pair = (name.clone(), client.to_owned());
        c.pairs.remove(&pair);
        if !c.known.contains_key(&pair) {
            make_room(&mut c.known, |at| *at);
        }
        c.known.insert(pair, Instant::now());
        if let Some(w) = c.names.get_mut(&name) {
            w.count = w.count.saturating_sub(1);
        }
    }
}

// --- The first admin ---

/// On a fresh install (no users at all), creates `admin`. Its password is
/// `CENSUS_ADMIN_PASSWORD`, or a random one written once to the log (Yagra does the same).
pub(crate) async fn ensure_first_admin(pool: &PgPool) -> anyhow::Result<()> {
    let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(pool)
        .await?;
    if any {
        return Ok(());
    }
    let given = std::env::var("CENSUS_ADMIN_PASSWORD")
        .ok()
        .filter(|p| !p.is_empty());
    let password = match &given {
        Some(p) => p.clone(),
        None => {
            let mut b = [0u8; 12];
            rand::thread_rng().fill_bytes(&mut b);
            hex(&b)
        }
    };
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO users (id, username, display_name, role, auth_source, password_hash) \
         SELECT $1, 'admin', 'Administrator', 'admin', 'local', $2 \
         WHERE NOT EXISTS (SELECT 1 FROM users)",
    )
    .bind(id)
    .bind(hash_password(&password)?)
    .execute(pool)
    .await?
    .rows_affected();
    if inserted == 1 {
        if given.is_some() {
            tracing::warn!("created the first account 'admin' with CENSUS_ADMIN_PASSWORD");
        } else {
            tracing::warn!(
                password = %password,
                "created the first account 'admin'; sign in with this password and change it"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_admin_can_do_everything_and_a_viewer_only_read() {
        for p in Privilege::ALL {
            assert!(Role::Admin.grants(p));
            assert_eq!(Role::Viewer.grants(p), p == Privilege::Read);
        }
        assert!(Role::Finance.grants(Privilege::SeeAmounts));
        assert!(!Role::Editor.grants(Privilege::SeeAmounts));
        assert!(!Role::Finance.grants(Privilege::EditLedger));
    }

    #[test]
    fn a_token_never_manages_access_or_settings_and_is_capped_by_its_owner() {
        let mut c = Caller {
            user_id: Uuid::nil(),
            username: "admin".into(),
            role: Role::Admin,
            token: Some(TokenUse {
                name: "script".into(),
                access: TokenAccess::Write,
            }),
        };
        assert!(c.can(Privilege::EditLedger));
        assert!(!c.can(Privilege::ManageAccess));
        assert!(!c.can(Privilege::ManageSettings));
        assert!(!c.can(Privilege::ManageSources));
        c.role = Role::Viewer;
        assert!(!c.can(Privilege::EditLedger));
        assert_eq!(c.actor(), "admin (token:script)");
        assert_eq!(c.via(), "api_token");
    }

    #[test]
    fn a_password_round_trips_and_an_unknown_user_never_matches() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(verify_password("correct horse battery", Some(&h)));
        assert!(!verify_password("wrong", Some(&h)));
        assert!(!verify_password("census-timing-equaliser", None));
    }

    #[test]
    fn tokens_have_the_shapes_the_guard_accepts() {
        assert!(is_well_formed(&new_session_token()));
        assert!(is_well_formed(&new_api_token()));
        assert!(!is_well_formed("cat_short"));
        assert!(!is_well_formed("not a token"));
        assert_eq!(token_hash("x").len(), 64);
    }

    #[test]
    fn the_throttle_waits_after_five_failures_and_doubles() {
        let t = Throttle::default();
        let now = Instant::now();
        // Five free attempts, and the sixth is let through but starts the wait.
        for _ in 0..6 {
            assert!(t.attempt("Admin", "a", now).is_ok());
        }
        assert_eq!(t.attempt(" ADMIN ", "a", now), Err(2));
        let later = now + Duration::from_secs(2);
        assert!(t.attempt("admin", "a", later).is_ok());
        assert_eq!(t.attempt("admin", "a", later), Err(4));
        t.succeeded("admin", "a");
        assert!(t.attempt("admin", "a", later).is_ok());
    }

    #[test]
    fn attempts_sent_side_by_side_cannot_pass_the_limit() {
        // Nothing has failed yet when the requests arrive: each reservation counts at once.
        let t = Throttle::default();
        let now = Instant::now();
        let let_through = (0..50)
            .filter(|_| t.attempt("admin", "a", now).is_ok())
            .count();
        assert_eq!(let_through, 6);
    }

    #[test]
    fn failing_on_purpose_from_one_machine_does_not_lock_the_name_out_of_another() {
        let t = Throttle::default();
        let now = Instant::now();
        for _ in 0..10 {
            let _ = t.attempt("admin", "attacker", now);
        }
        assert!(t.attempt("admin", "attacker", now).is_err());
        assert!(t.attempt("admin", "admin-desk", now).is_ok());
    }

    #[test]
    fn guesses_spread_over_many_machines_stop_at_the_hourly_ceiling() {
        let t = Throttle::default();
        let now = Instant::now();
        let let_through = (0..200)
            .filter(|i| t.attempt("admin", &format!("m{i}"), now).is_ok())
            .count();
        assert_eq!(let_through, NAME_CEILING as usize);
        // A good password gives its reserved attempt back, so the right person is never what
        // fills the ceiling.
        let later = now + NAME_WINDOW;
        assert!(t.attempt("admin", "desk", later).is_ok());
        t.succeeded("admin", "desk");
        assert_eq!(t.inner.lock().unwrap().names["admin"].count, 0);
    }

    #[test]
    fn one_address_cannot_fill_the_queue_for_the_others() {
        let mine: Vec<_> = (0..MAX_PLACES + 5)
            .filter_map(|_| Place::take("192.0.2.66"))
            .collect();
        assert_eq!(mine.len(), MAX_PLACES);
        assert!(Place::take("192.0.2.7").is_some());
        drop(mine);
        assert!(Place::take("192.0.2.66").is_some());
    }

    #[test]
    fn asking_how_long_to_wait_counts_nothing() {
        let t = Throttle::default();
        let now = Instant::now();
        for _ in 0..20 {
            assert_eq!(t.waiting("admin", "a", now), None);
        }
        for _ in 0..6 {
            t.attempt("admin", "a", now).unwrap();
        }
        assert_eq!(t.waiting("ADMIN", "a", now), Some(2));
        assert_eq!(t.waiting("admin", "b", now), None);
    }

    #[test]
    fn a_flood_of_names_is_bounded_and_does_not_free_the_one_being_guessed() {
        let t = Throttle::default();
        let now = Instant::now();
        for _ in 0..7 {
            let _ = t.attempt("admin", "a", now);
        }
        for i in 0..MAX_ENTRIES + 50 {
            let _ = t.attempt(&format!("n{i}"), "a", now);
        }
        {
            let c = t.inner.lock().unwrap();
            assert!(c.names.len() <= MAX_ENTRIES && c.pairs.len() <= MAX_ENTRIES);
        }
        assert!(t.attempt("admin", "a", now).is_err());
    }

    #[tokio::test]
    async fn a_check_in_its_turn_gives_the_same_verdict() {
        let phc = hash_password("a long password").unwrap();
        for (given, ok) in [("a long password", true), ("another one", false)] {
            let turn = check_turn("t").await.unwrap();
            assert_eq!(turn.verify(given.into(), Some(phc.clone())).await, ok);
        }
        let turn = check_turn("t").await.unwrap();
        assert!(!turn.verify("a long password".into(), None).await);
    }

    #[test]
    fn an_address_that_signed_in_before_is_not_held_by_the_ceiling() {
        let t = Throttle::default();
        let now = Instant::now();
        assert!(t.attempt("admin", "desk", now).is_ok());
        t.succeeded("admin", "desk");
        for i in 0..200 {
            let _ = t.attempt("admin", &format!("m{i}"), now);
        }
        assert!(t.attempt("admin", "new-machine", now).is_err());
        assert!(t.attempt("admin", "desk", now).is_ok());
    }
}
