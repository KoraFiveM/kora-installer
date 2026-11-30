//! Kora Panel HTTP server: security middleware, sessions, jobs/SSE, embedded UI.
#[doc(hidden)]
pub mod audit;
pub mod elevated;
mod error;
pub mod handlers;
mod jobs;
pub mod launch;
pub mod machine_alerts;
pub mod remote;
pub mod routes;
pub mod security;
mod static_ui;
pub mod tls;
pub mod txgate;
mod wire_from;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use axum::{middleware, Json, Router};
use kora_core::api::{wire, Backend, JobRegistry, Op};
use kora_core::installer::registry::ServerEntry;
use serde_json::json;

pub use error::{blocking, ApiError};
pub use jobs::{JobMessage, Jobs, MemoryJobs, NoJobs};

pub const DEFAULT_PORT: u16 = 47120;
pub const BODY_LIMIT: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PanelError {
    #[error("cannot listen on {addr}: {source} ({hint})")]
    Bind { addr: SocketAddr, source: std::io::Error, hint: String },
    /// Remote access is not set up for this bind, or its settings file cannot be read.
    #[error("{0}")]
    Remote(String),
    #[error("server error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct PanelOptions {
    pub bind: IpAddr,
    pub port: u16,
    pub open_browser: bool,
    pub token: Option<String>,
    /// `--remote`: allow remote access for this run (a non-loopback `bind` needs this or saved settings).
    pub remote: bool,
    /// Where the remote access settings live; `None` is `<kora home>/panel.json`.
    pub remote_config: Option<PathBuf>,
    /// `--tailscale`: besides `bind` (loopback), also listen on this machine's Tailscale addresses.
    /// They are looked up when the panel starts (and again until Tailscale is up), never stored, so
    /// a changed address or a slow Tailscale at boot needs nothing from the user. Only while remote
    /// access is on in the settings: the settings decide who gets in.
    pub tailscale: bool,
    /// `--allow-public`: let `bind` be a public address or every interface (plain HTTP on the internet).
    pub allow_public: bool,
    /// The page the browser opens on (`/install`); `None` is the start page.
    pub landing: Option<String>,
}

impl Default for PanelOptions {
    fn default() -> Self {
        Self { bind: IpAddr::V4(Ipv4Addr::LOCALHOST), port: DEFAULT_PORT, open_browser: true, token: None, remote: false, remote_config: None, tailscale: false, allow_public: false, landing: None }
    }
}

/// Makes a [`Backend`] for one request (the real one is `SystemBackend`; tests use a fake).
pub type BackendFactory = Arc<dyn Fn() -> Box<dyn Backend + Send> + Send + Sync>;

#[derive(Clone)]
pub struct AppState {
    pub token: Arc<String>,
    pub allowed_hosts: Arc<Vec<String>>,
    pub sessions: Arc<security::Sessions>,
    pub limiter: Arc<security::Limiter>,
    /// What `GET /jobs/{id}` and its SSE stream read.
    pub jobs: Arc<dyn Jobs>,
    /// Where handlers start jobs. In `run()` this is also `jobs`.
    pub registry: JobRegistry,
    pub backend: BackendFactory,
    /// The bound address (its port is part of every allowed `Host`).
    pub addr: SocketAddr,
    /// Optional remote access: settings, identity providers, roles. Off unless configured.
    pub remote: Arc<remote::Remote>,
    /// One-time codes for sign-in links (`/#code=...`).
    pub link_codes: Arc<security::LinkCodes>,
    /// Open live streams of remote callers.
    pub streams: Arc<security::StreamLimits>,
    /// The one poller behind every `GET /events` stream.
    pub events: Arc<handlers::system::EventsHub>,
    /// The last `GET /fleet` answer, for a few seconds.
    pub fleet_cache: Arc<handlers::hub::FleetCache>,
    /// txAdmin through the panel: tickets, sessions and the per-server gateway listeners.
    pub txgate: Arc<txgate::Gate>,
    /// The Kora folder whose store gets an audit row for every state-changing request. `None` (the default: tests and
    /// embedders) records nothing and never touches the disk; the real panel sets it ([`AppState::with_audit`]).
    pub audit_home: Option<std::path::PathBuf>,
    /// The certificate in use (inactive until the panel loads one: plain HTTP).
    pub tls: tls::TlsState,
    /// Loads and renews the certificate (the real panel; `None` in tests and for embedders).
    pub tls_manager: Option<Arc<tls::manager::Manager>>,
    /// Sign-in ceremonies in flight (passkeys, one-time-code set-ups).
    pub auth: Arc<remote::auth::AuthState>,
}

impl AppState {
    /// `addr` is the bound socket address; it defines the allowed `Host` values.
    pub fn new(token: String, addr: SocketAddr, jobs: Arc<dyn Jobs>) -> Self {
        let mut hosts = vec![addr.to_string()];
        if addr.ip().is_loopback() {
            hosts.push(format!("localhost:{}", addr.port()));
        }
        Self {
            link_codes: Arc::new(security::LinkCodes::new(&token)),
            token: Arc::new(token),
            allowed_hosts: Arc::new(hosts),
            sessions: Arc::default(),
            limiter: Arc::new(security::Limiter::new(10, Duration::from_secs(60))),
            jobs,
            registry: JobRegistry::new(),
            backend: Arc::new(|| Box::new(kora_core::api::SystemBackend)),
            addr,
            // Memory only by default: nothing on disk is read, so tests and embedders stay local.
            remote: Arc::new(remote::Remote::memory()),
            streams: Arc::default(),
            events: Arc::default(),
            fleet_cache: Arc::default(),
            txgate: Arc::default(),
            audit_home: None,
            tls: tls::TlsState::new(),
            tls_manager: None,
            auth: Arc::default(),
        }
    }
    /// Serve with this certificate state (the panel's own, shared with its [`tls::manager::Manager`]).
    pub fn with_tls(mut self, t: tls::TlsState) -> Self {
        self.tls = t;
        self
    }
    /// Serve with this manager's certificate, and let Settings renew it.
    pub fn with_tls_manager(mut self, m: Arc<tls::manager::Manager>) -> Self {
        self.tls = m.state.clone();
        self.tls_manager = Some(m);
        self
    }
    /// Record state-changing requests in the audit log of the store in this Kora folder.
    pub fn with_audit(mut self, home: std::path::PathBuf) -> Self {
        self.audit_home = Some(home);
        self
    }
    /// A one-time code for a sign-in link: `http://127.0.0.1:<port>/#code=<code>`. Works once, for
    /// [`security::LINK_CODE_TTL`], from this computer only.
    pub fn mint_link_code(&self) -> String {
        self.link_codes.mint()
    }
    /// A place for one more live stream: always for this computer; for a remote caller only while it
    /// (and everyone together) is under the caps.
    pub fn stream_permit(&self, caller: &remote::Caller) -> Result<Option<security::StreamPermit>, ApiError> {
        if !caller.remote {
            return Ok(None);
        }
        let who = caller.identity.as_ref().map(|i| format!("{:?}:{}", i.provider, i.name)).unwrap_or_default();
        self.streams.acquire(&who).map(Some)
    }
    pub fn with_remote(mut self, r: Arc<remote::Remote>) -> Self {
        self.remote = r;
        self
    }
    /// Is `host` (a `Host` header, or the host part of an `Origin`) one this panel answers to? The bound
    /// address and `localhost` always; names from the remote settings only while remote access is on.
    pub fn host_ok(&self, host: &str) -> bool {
        if self.allowed_hosts.iter().any(|a| a.eq_ignore_ascii_case(host)) {
            return true;
        }
        self.remote.enabled() && remote::extra_host_allowed(host, &self.remote.extra_hosts(), self.addr.port())
    }
    /// The real setup: `SystemBackend` and one registry that both starts and serves jobs.
    pub fn system(token: String, addr: SocketAddr) -> Self {
        let registry = JobRegistry::new();
        let mut st = Self::new(token, addr, Arc::new(registry.clone()));
        st.registry = registry;
        st
    }
    pub fn with_backend(mut self, f: BackendFactory) -> Self {
        self.backend = f;
        self
    }
    /// Use `registry` for starting jobs and for `GET /jobs/...`.
    pub fn with_registry(mut self, registry: JobRegistry) -> Self {
        self.jobs = Arc::new(registry.clone());
        self.registry = registry;
        self
    }
    pub fn backend(&self) -> Box<dyn Backend + Send> {
        (self.backend)()
    }
    /// Find a registered server by name (blocking: call inside [`blocking`]).
    pub fn entry(&self, name: &str) -> Result<ServerEntry, ApiError> {
        let list = self.backend().list().map_err(ApiError::internal)?;
        list.into_iter().find(|e| e.name == name).ok_or_else(|| ApiError::not_found(format!("There is no server named '{name}'.")))
    }
    /// Start a job for `op`; `202 {"job": id}`, or `409 conflict` when the server is busy.
    pub fn spawn_job<F>(&self, op: Op, server: Option<String>, f: F) -> Result<Response, ApiError>
    where
        F: FnOnce(&kora_core::api::JobHandle) -> kora_core::api::JobResult + Send + 'static,
    {
        // A job changes what the fleet shows: forget the cached list when it starts and when it ends.
        self.fleet_cache.clear();
        let cache = self.fleet_cache.clone();
        let body = move |h: &kora_core::api::JobHandle| {
            let r = f(h);
            cache.clear();
            r
        };
        let server_name = server.clone();
        match self.registry.spawn(op, server, body) {
            Ok(id) => {
                let mut resp = (StatusCode::ACCEPTED, Json(json!({"job": id.0}))).into_response();
                // The guard follows the job to its end for the audit log.
                resp.extensions_mut().insert(audit::JobStarted { id: id.0.clone(), server: server_name });
                Ok(resp)
            }
            Err(c) => Err(ApiError::conflict(conflict_message(&c))),
        }
    }
    /// Replace where session expiry reads the time (tests).
    pub fn with_session_clock(mut self, clock: security::Clock) -> Self {
        self.sessions = Arc::new(security::Sessions::with_clock(clock));
        self
    }
    pub fn with_limiter(mut self, max: u32, lockout: Duration) -> Self {
        self.limiter = Arc::new(security::Limiter::new(max, lockout));
        self
    }
}

/// "Busy" without the running job's id: the id is all it takes to follow that job, and the UI never
/// needed it here.
pub(crate) fn conflict_message(c: &kora_core::api::jobs::Conflict) -> String {
    format!("Another operation is already running for '{}'. Wait for it to finish, then try again.", c.server)
}

use wire::SessionRequest as SessionReq;

/// `GET /meta`. `identity` is `null` unless the request carries a valid session or bearer token;
/// then it is `{name, provider: local|tailscale|token, role: viewer|operator|admin}` and `remote` says
/// whether the request came from another computer. The UI reads these to hide what the role cannot do.
pub(crate) async fn meta(Extension(caller): Extension<remote::Caller>, State(st): State<AppState>) -> Response {
    let local = !caller.remote;
    let mut r = Json(wire::Meta {
        version: env!("CARGO_PKG_VERSION").into(),
        api: 1,
        platform: if cfg!(windows) { wire::PlatformName::Windows } else { wire::PlatformName::Linux },
        ops: Op::ALL.iter().map(|o| o.name().to_string()).collect(),
        node: hostname(),
        identity: caller.identity.as_ref().map(wire::Identity::from),
        remote: caller.remote,
        // May this remote session use the destructive actions? A Tailscale identity always may; a token
        // session only once `kora panel remote-actions on` has been run. (Installing needs neither.)
        allow_remote_destructive: caller.remote && caller.identity.as_ref().is_some_and(|i| i.provider == remote::Provider::Tailscale || st.remote.config().allow_remote_destructive),
        // A token sign-in of someone with no passkey or one-time codes yet: the page suggests setting one up.
        auth_upgrade: caller.remote
            && caller
                .identity
                .as_ref()
                .is_some_and(|i| i.provider == remote::Provider::Token && st.remote.auth_store().ok().and_then(|s| remote::auth::db::state(&s, &i.name).ok()).is_some_and(|s| !s.strong())),
    })
    .into_response();
    // Which panel this is (a hash of its token), so `kora` on this computer can tell its own panel from
    // another account's on the same port. Never sent to other computers.
    if local {
        if let Ok(v) = HeaderValue::from_str(&security::instance_id(&st.token)) {
            r.headers_mut().insert(security::INSTANCE_HEADER, v);
        }
    }
    r
}

fn hostname() -> String {
    for k in ["HOSTNAME", "COMPUTERNAME"] {
        if let Ok(v) = std::env::var(k) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "unknown".into())
}

/// `POST /session`. Local: `{"token"}` (the launch token, or a sign-in code, as pasted) or `{"code"}` (from
/// a sign-in link). Remote: `{"token"}` (a user token) or `{}` (Tailscale identity). Answers
/// `{"ok": true, "identity", "secret"}` and sets the session cookie; the page must send `secret` back with
/// every request (header `X-Kora-Session`, or `?ks=` on a stream). A session the request was already
/// signed in with is ended, so signing in again does not leave the old one behind.
pub(crate) async fn session_create(
    State(st): State<AppState>,
    Extension(caller): Extension<remote::Caller>,
    Extension(transport): Extension<tls::serve::Transport>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SessionReq>,
) -> Result<Response, ApiError> {
    let token = req.token.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let code = req.code.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let (session, identity) = if caller.remote {
        if code.is_some() {
            return Err(ApiError::forbidden("Sign-in links only work on the computer that runs Kora. Sign in with your passkey, a one-time code or your Tailscale account."));
        }
        remote_sign_in(&st, &caller, token).await?
    } else {
        if token.is_none() && code.is_none() {
            // A Tailscale sign-in try from this computer: it can never work here, so it is not counted
            // as a failed attempt either.
            return Err(ApiError::bad_request("Tailscale sign-in is for other devices; use the link from `kora panel` here."));
        }
        if st.limiter.locked() {
            return Err(ApiError::rate_limited("too many failed attempts, try again later"));
        }
        use security::CodeUse;
        let outcome = match (code, token) {
            (Some(c), _) => st.link_codes.check(c),
            // A pasted code from a link arrives as `token` (the box takes either); one attempt either way.
            (None, Some(t)) if security::ct_eq(t, &st.token) => CodeUse::Accepted,
            (None, Some(t)) => st.link_codes.check(t),
            (None, None) => CodeUse::Invalid,
        };
        match outcome {
            CodeUse::Accepted => {}
            // A real link of this panel that ran out or was opened twice: not a guess, so not counted.
            CodeUse::Stale => return Err(ApiError::unauthorized("That sign-in link was already used or has expired (links work once, for 30 minutes). Get a new one with `kora panel --print-link`.")),
            CodeUse::Invalid => {
                st.limiter.failure();
                return Err(ApiError::unauthorized(if code.is_some() {
                    "That sign-in link is not for this panel. It may belong to another account's Kora Panel, or the sign-in token was changed. Get a new one with `kora panel --print-link` (as the account that runs the panel)."
                } else {
                    "That sign-in code or link is not right. Get a new link with `kora panel --print-link`."
                }));
            }
        }
        st.limiter.success();
        (st.sessions.create(), remote::Identity::local())
    };
    if let Some(old) = security::current_session(&st, &headers, caller.remote) {
        st.sessions.remove(&old);
    }
    let cookie = format!("{}={}; {}", security::cookie_name(st.addr.port()), session.id, tls::rules::cookie_attrs(transport.secure));
    let mut r = Json(wire::SessionCreated { ok: true, identity: (&identity).into(), secret: session.secret.clone() }).into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).expect("ascii cookie"));
    // Older versions used one name for every port, sent to every service on this host: drop it.
    r.headers_mut().append(header::SET_COOKIE, HeaderValue::from_str(&format!("{}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0", security::COOKIE)).expect("ascii cookie"));
    Ok(r)
}

/// `POST /session/link`: a one-time sign-in code, `{"code", "expires_in": 600}`. Only for a caller on this
/// computer that is already signed in (the launch token as a bearer token, or a local session).
pub(crate) async fn session_link(State(st): State<AppState>, Extension(caller): Extension<remote::Caller>) -> Result<Json<wire::SessionLink>, ApiError> {
    let local = !caller.remote && caller.identity.as_ref().is_some_and(|i| i.provider == remote::Provider::Local);
    if !local {
        return Err(ApiError::forbidden("Sign-in links can only be made on the computer that runs Kora."));
    }
    Ok(Json(wire::SessionLink { code: st.mint_link_code(), expires_in: security::LINK_CODE_TTL.as_secs() }))
}

/// `POST /session/logout`: forget this session and clear the cookie. 204.
pub(crate) async fn session_logout(
    State(st): State<AppState>,
    Extension(caller): Extension<remote::Caller>,
    Extension(transport): Extension<tls::serve::Transport>,
    req_headers: axum::http::HeaderMap,
) -> Response {
    let name = security::cookie_name(st.addr.port());
    // Only the session this request proves (cookie and secret); a cookie on its own ends nothing.
    if let Some(id) = security::current_session(&st, &req_headers, caller.remote) {
        st.sessions.remove(&id);
    }
    let mut r = StatusCode::NO_CONTENT.into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&format!("{name}=; {}; Max-Age=0", tls::rules::cookie_attrs(transport.secure))).expect("ascii cookie"));
    r
}

/// Sign in from another computer: a per-user token, or (no token) the Tailscale identity of the peer.
/// The launch token is not accepted here. Failed tokens are counted on their own limiter.
async fn remote_sign_in(st: &AppState, caller: &remote::Caller, token: Option<&str>) -> Result<(security::NewSession, remote::Identity), ApiError> {
    let r = &st.remote;
    // Counted per source address: one person guessing does not lock out everyone else.
    let ip = caller.peer.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |p| p.ip());
    // The guard refuses these already; a program on this computer must never be taken for the owner.
    if r.is_self_ip(ip) {
        return Err(ApiError::forbidden(security::SELF_ADDRESS_REFUSED));
    }
    if r.limiter.locked(ip) {
        return Err(ApiError::rate_limited("too many failed attempts, try again later"));
    }
    let identity = match token {
        Some(t) => {
            // Only an old per-user token link signs a person in. An API token (for scripts) is a different kind and
            // never makes a session; it is refused here as any other unknown value.
            let found = r.identity_for_token(t);
            let Some(id) = found.as_ref() else {
                r.limiter.failure(ip);
                return Err(ApiError::unauthorized("invalid token"));
            };
            let strong = r.auth_store().ok().and_then(|s| remote::auth::db::state(&s, &id.name).ok()).is_some_and(|s| s.strong());
            if let remote::auth::state::TokenSignIn::Refused(why) = remote::auth::state::token_sign_in(r.config().require_strong_auth, strong) {
                if let Some(home) = &st.audit_home {
                    kora_core::store::audit::record_quiet(
                        home,
                        &kora_core::store::audit::New {
                            op: "session_create".into(),
                            actor_kind: kora_core::store::audit::actor::REMOTE.into(),
                            actor_name: Some(id.name.clone()),
                            provider: Some("token".into()),
                            role: Some(id.role.as_str().into()),
                            result: kora_core::store::audit::result::REFUSED.into(),
                            detail: Some("token sign-in refused: a passkey or one-time codes are required".into()),
                            ..Default::default()
                        },
                    );
                }
                return Err(ApiError::forbidden(why));
            }
            found
        }
        None => {
            if !r.config().tailscale {
                return Err(ApiError::unauthorized("Sign in with your passkey or a one-time code."));
            }
            let peer = caller.peer.ok_or_else(|| ApiError::unauthorized("Could not tell where you are connecting from."))?;
            let remote = st.remote.clone();
            let login = blocking(move || remote.whois(peer).map_err(ApiError::unauthorized)).await?;
            let found = r.identity_for_tailscale(&login);
            if found.is_none() {
                return Err(ApiError::unauthorized(format!("The Tailscale account {login} is not allowed on this panel. Ask an administrator to add it.")));
            }
            found
        }
    };
    let identity = identity.expect("checked above");
    r.limiter.success(ip);
    let session = st.sessions.create_for(identity.provider, &identity.name, true, identity.role);
    Ok((session, identity))
}

async fn fallback(req: Request) -> Response {
    let path = req.uri().path().to_string();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found("unknown API route").into_response();
    }
    match *req.method() {
        Method::GET | Method::HEAD => static_ui::serve(&path),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

pub fn router(state: AppState) -> Router {
    let api = routes::api_routes().fallback(|| async { ApiError::not_found("unknown API route") });
    Router::new().nest("/api/v1", api).fallback(fallback).layer(DefaultBodyLimit::max(BODY_LIMIT)).layer(middleware::from_fn_with_state(state.clone(), security::guard)).with_state(state)
}

/// Listen on this machine's Tailscale addresses as well (`--tailscale`), on the panel's port.
///
/// Tailscale may start after the panel (at boot) or change its addresses, so this asks it again:
/// every few seconds until it answers, then every minute for new addresses. Every listener serves the
/// same router: the guard sees the peer, so tailnet visitors are remote callers (Tailscale identity or a
/// user token, their role, no destructive actions unless allowed), never local ones.
async fn serve_tailnet(state: AppState, port: u16) {
    let mut bound: Vec<IpAddr> = Vec::new();
    let mut reported: Vec<IpAddr> = Vec::new();
    let mut announced = false;
    loop {
        let rem = state.remote.clone();
        let status = tokio::task::spawn_blocking(move || rem.tailscale_status()).await.ok().flatten().filter(|s| s.running);
        if let Some(s) = status {
            // The names a browser on the tailnet uses (MagicDNS name, short name, addresses).
            state.remote.set_dynamic_hosts(s.host_names());
            state.remote.set_self_ips(s.ips.clone());
            for ip in s.ips.iter().copied().filter(|ip| remote::is_tailnet_ip(*ip)) {
                if bound.contains(&ip) {
                    continue;
                }
                match tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await {
                    Ok(l) => {
                        bound.push(ip);
                        state.txgate.add_ip(&state, ip);
                        // HTTPS here as soon as there is a certificate (a tailnet name gets a real one); plain until then.
                        let (app, tls, st2) = (router(state.clone()), state.tls.clone(), state.clone());
                        let host_ok: tls::serve::HostCheck = Arc::new(move |h: &str| st2.host_ok(h));
                        tokio::spawn(async move {
                            let _ = tls::serve::serve(l, app, Some(tls), host_ok, std::future::pending()).await;
                        });
                    }
                    Err(e) if !reported.contains(&ip) => {
                        reported.push(ip);
                        eprintln!("Could not listen on the Tailscale address {ip} port {port} ({e}). Kora keeps trying.");
                    }
                    Err(_) => {}
                }
            }
            let scheme = if state.tls.active() { "https" } else { "http" };
            if !bound.is_empty() {
                state.remote.set_tailnet_url(s.url_with(scheme, port));
            }
            if !announced && !bound.is_empty() {
                announced = true;
                if let Some(u) = s.url_with(scheme, port) {
                    println!("Your Tailscale devices can open the panel at {u}");
                }
            }
        }
        let wait = if bound.is_empty() { 5 } else { 60 };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

/// Listen on `addr`, waiting up to 10 s while the port is still taken: right after a restart the old
/// panel may not have let go of it yet.
async fn bind_retrying(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match tokio::net::TcpListener::bind(addr).await {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && std::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            r => return r,
        }
    }
}

/// Run the panel until Ctrl+C. Blocking; builds its own tokio runtime.
pub fn run(opts: PanelOptions) -> Result<(), PanelError> {
    let path = opts.remote_config.clone().unwrap_or_else(remote::config::default_path);
    let rem = remote::Remote::from_file(path).map_err(PanelError::Remote)?.forced(opts.remote).with_whois(Arc::new(remote::SystemWhois));
    let non_loopback = !opts.bind.to_canonical().is_loopback();
    if opts.tailscale && non_loopback {
        return Err(PanelError::Remote("--tailscale already listens on this computer and on its Tailscale addresses: leave out --bind.".into()));
    }
    if non_loopback && rem.enabled() {
        rem.learn_self_names();
    }
    let mut warnings = remote::bind_plan(opts.bind, rem.enabled(), opts.allow_public, &rem.config(), &rem.extra_hosts()).map_err(PanelError::Remote)?;
    // HTTPS: load the certificate now (a listener that other computers can reach serves HTTPS as soon as there is one).
    let home = kora_core::installer::registry::kora_home();
    let tls_mgr = Arc::new(tls::manager::Manager::new(home, Arc::new(remote::SystemWhois)));
    let mut hint_names = rem.extra_hosts();
    if non_loopback && !opts.bind.is_unspecified() {
        hint_names.push(opts.bind.to_string());
    }
    tls_mgr.set_hints(tls::manager::Hints { names: hint_names, tailnet: opts.tailscale });
    let wants_tls = non_loopback || opts.tailscale;
    if wants_tls {
        if let Err(e) = tls_mgr.reload(true) {
            warnings.push(format!("HTTPS is not available: {e}"));
        }
    }
    let has_https = tls_mgr.state.active();
    tls::rules::allow_public_check(opts.allow_public, opts.bind, has_https, rem.config().trusted_proxy.is_some()).map_err(PanelError::Remote)?;
    if has_https {
        warnings.retain(|w| w != remote::PLAIN_HTTP_WARNING);
    } else if non_loopback && tls::rules::plain_is_risky(opts.bind) && rem.config().trusted_proxy.is_none() {
        warnings.retain(|w| w != remote::PLAIN_HTTP_WARNING);
        warnings.push(tls::plain_http_warning(&format!("{}:{}", opts.bind, opts.port)));
    }
    if let Some(e) = tls_mgr.state.last_error() {
        warnings.push(format!("HTTPS: {e}"));
    }
    let rem = Arc::new(rem);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async move {
        let addr = SocketAddr::new(opts.bind, opts.port);
        let listener = bind_retrying(addr).await.map_err(|source| {
            let hint = match (source.kind(), launch::port_owner(addr.port())) {
                (std::io::ErrorKind::AddrInUse, Some(owner)) => {
                    format!("the account {owner} is using this port, maybe with its own Kora Panel; run `kora panel --setup` to move this account's panel to a free port, or choose --port")
                }
                _ => "is another panel running? choose --port".to_string(),
            };
            PanelError::Bind { addr, source, hint }
        })?;
        let addr = listener.local_addr()?;
        let token = opts.token.clone().unwrap_or_else(security::random_hex);
        // The real panel keeps its jobs in the store: history survives a restart, and what was running when the last panel died is
        // marked interrupted. (Tests use `AppState::system` with the in-memory registry and never touch the Kora folder.)
        let mut state =
            AppState::system(token.clone(), addr).with_registry(JobRegistry::durable()).with_audit(kora_core::installer::registry::kora_home()).with_remote(rem).with_tls_manager(tls_mgr.clone());
        // Used sign-in codes stay used across a restart (codes themselves are signed and need no memory).
        state.link_codes = Arc::new(security::LinkCodes::new(&token).persist_used(kora_core::monitor::panel_service::home().join("panel-link-codes-used")));
        tokio::spawn(tls_mgr.clone().maintain());
        for w in &warnings {
            eprintln!("{w}");
        }
        let scheme = if non_loopback && has_https { "https" } else { "http" };
        if non_loopback {
            println!("Kora Panel: {scheme}://{addr}/");
            println!("Sign in with a passkey or one-time codes (`kora panel user invite <name> --role <role>`), or, if set up, your Tailscale account.");
            if let Some(i) = tls_mgr.state.info().filter(|i| i.source == tls::CertSource::SelfSigned) {
                println!("This panel uses a certificate Kora made. Fingerprint to compare in your browser: {}", i.fingerprint);
            }
        } else if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
            // A service: what it prints ends up in the system log, which other accounts may read
            // (Linux: the `adm` group). So no sign-in link there; `--print-link` makes one when asked.
            println!("Kora Panel: http://{addr}/ (get a sign-in link with `kora panel --print-link`)");
        } else {
            // A one-time code, not the token: the link may end up in a browser's history.
            let url = launch::code_link(addr.port(), &state.mint_link_code());
            let url = launch::with_landing(&url, opts.landing.as_deref().unwrap_or("/"));
            println!("Kora Panel: {url}");
            println!("The link works once, within 30 minutes. `kora panel --print-link` makes a new one while this runs.");
            // The tunnel hint is for people on a machine without a desktop, whether or not we would have
            // tried to open a browser (`--no-open` must not hide it).
            if launch::is_headless() {
                println!("No screen here: on your own computer, run this first, then open the link there:");
                println!("  {}", launch::ssh_hint(addr.port(), &launch::real_env));
            } else if opts.open_browser {
                // Waits for the opener's exit status, so keep it off the server's threads.
                let url = url.clone();
                std::thread::spawn(move || {
                    if let Err(e) = launch::open_browser(&url) {
                        println!("Could not open a browser ({e}); open the link above yourself.");
                    }
                });
            }
        }
        if opts.tailscale {
            // Always listen: while remote access is off the guard refuses every remote caller, and turning
            // it on in the settings then works at once, without a restart.
            if !state.remote.enabled() {
                println!("Remote access is turned off in the settings: Tailscale devices are refused until it is on (`kora panel --tailscale`).");
            }
            tokio::spawn(serve_tailnet(state.clone(), addr.port()));
        }
        println!("Press Ctrl+C to stop.");
        // Sample the servers and raise alerts for as long as the panel runs.
        let monitor = handlers::monitor::start_system_monitor(state.backend.clone());
        // Make the backups the schedules ask for (only while the panel runs).
        let backup_scheduler = handlers::backups::start_scheduler(state.backend.clone(), monitor.clone());
        // Machine-level alerts: the panel's certificate and Kora's administrator service.
        let machine_alerts = machine_alerts::start(monitor.clone(), tls_mgr.state.clone());
        // Forward the game port on the router for servers that have it switched on (and run without a service).
        let port_keeper = kora_core::reach::forward::keeper::spawn_panel_keeper();
        // Loopback is plain HTTP by default; any other address serves HTTPS once there is a certificate.
        let main_tls = (tls::rules::listener_kind(addr.ip(), false) == tls::rules::Listener::Tls).then(|| tls_mgr.state.clone());
        let st_hosts = state.clone();
        let host_ok: tls::serve::HostCheck = Arc::new(move |h: &str| st_hosts.host_ok(h));
        let served = tls::serve::serve(listener, router(state), main_tls, host_ok, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
        monitor.stop();
        machine_alerts.stop();
        backup_scheduler.stop();
        port_keeper.stop();
        served?;
        Ok(())
    })
}
