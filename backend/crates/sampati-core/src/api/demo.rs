//! Runtime side of the demo workspace: opening, seeding, resetting and removing it, and sending
//! requests that ask for it to the demo workspace instead of the primary one.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tower::Service;

use crate::api::auth::{DEMO_COOKIE_NAME, extract_bearer_or_cookie};
use crate::api::{AppState, workspace_routes};
use crate::core::demo::{
    DEMO_MAX_DATABASE_BYTES, DemoPaths, DemoSeedSummary, copy_compliance_packs, demo_dir_problem,
    demo_settings, find_existing, remove_all, seed_demo_workspace, write_marker,
};
use crate::core::extensions::NoopExtensionHooks;

/// Seeding, resetting and removing write and delete a whole workspace, so together they are
/// limited to this many per window for the instance.
const LIFECYCLE_RATE_LIMIT_MAX: usize = 6;
const LIFECYCLE_RATE_LIMIT_WINDOW_SECONDS: u64 = 300;
const LIFECYCLE_RATE_LIMIT_KEY: &str = "demo:lifecycle";
/// Room for the multipart framing around an upload of the largest allowed size.
const BODY_LIMIT_SLACK_BYTES: usize = 64 * 1024;

/// Request header that selects the workspace. The only recognised value is `demo`.
pub const WORKSPACE_HEADER: &str = "x-sampati-workspace";

#[derive(Debug)]
pub enum DemoError {
    /// Demo mode is switched off on this instance.
    Disabled,
    /// There is no pure-YAML compliance pack to build sample data from.
    NoPacks,
    /// `SAMPATI_DEMO_DIR` overlaps the primary workspace, so nothing is created or deleted.
    UnsafeDir(String),
    /// Too many seed, reset and remove calls. Carries the seconds to wait.
    RateLimited(u64),
    Internal(String),
}

#[derive(Clone)]
pub struct ActiveDemo {
    pub state: AppState,
    pub summary: DemoSeedSummary,
    router: Router,
}

struct DemoInner {
    primary: AppState,
    /// Set when the configured demo directory overlaps the primary workspace.
    dir_problem: Option<String>,
    /// Serialises seed, reset and remove so two requests never build the workspace twice.
    lifecycle: tokio::sync::Mutex<()>,
    active: RwLock<Option<ActiveDemo>>,
}

#[derive(Clone)]
pub struct DemoManager {
    inner: Arc<DemoInner>,
}

impl DemoManager {
    pub fn new(primary: AppState) -> Self {
        let wanted = primary.settings.demo_mode_enabled && !primary.settings.demo_workspace;
        let dir_problem = wanted
            .then(|| demo_dir_problem(&primary.settings))
            .flatten();
        if let Some(problem) = &dir_problem {
            tracing::error!("Demo mode is switched off: {problem}");
        }
        Self {
            inner: Arc::new(DemoInner {
                primary,
                dir_problem,
                lifecycle: tokio::sync::Mutex::new(()),
                active: RwLock::new(None),
            }),
        }
    }

    pub fn primary(&self) -> &AppState {
        &self.inner.primary
    }

    pub fn enabled(&self) -> bool {
        let settings = &self.inner.primary.settings;
        settings.demo_mode_enabled && !settings.demo_workspace && self.inner.dir_problem.is_none()
    }

    /// Whether the demo can be used at all, and if not, why.
    pub fn available(&self) -> Result<(), DemoError> {
        if let Some(problem) = &self.inner.dir_problem {
            return Err(DemoError::UnsafeDir(problem.clone()));
        }
        if !self.enabled() {
            return Err(DemoError::Disabled);
        }
        Ok(())
    }

    /// Count one seed, reset or remove against the instance-wide limit.
    pub fn throttle(&self) -> Result<(), DemoError> {
        let limiter = &self.inner.primary.rate_limiter;
        if let Some(wait) = limiter.retry_after(
            LIFECYCLE_RATE_LIMIT_KEY,
            LIFECYCLE_RATE_LIMIT_MAX,
            LIFECYCLE_RATE_LIMIT_WINDOW_SECONDS,
        ) {
            return Err(DemoError::RateLimited(wait));
        }
        limiter.record_failure(
            LIFECYCLE_RATE_LIMIT_KEY,
            LIFECYCLE_RATE_LIMIT_WINDOW_SECONDS,
        );
        Ok(())
    }

    fn loaded(&self) -> Option<ActiveDemo> {
        crate::sync_util::read_recovering(&self.inner.active).clone()
    }

    fn set_active(&self, value: Option<ActiveDemo>) {
        *crate::sync_util::write_recovering(&self.inner.active) = value;
    }

    /// Summary of the demo workspace if one exists, whether or not it is loaded yet.
    pub fn summary(&self) -> Option<DemoSeedSummary> {
        if !self.enabled() {
            return None;
        }
        self.loaded().map(|a| a.summary).or_else(|| {
            find_existing(&self.inner.primary.settings.demo_dir).map(|(_, summary)| summary)
        })
    }

    fn open(&self, paths: &DemoPaths, summary: DemoSeedSummary) -> Result<ActiveDemo, DemoError> {
        let primary = &self.inner.primary;
        let state = AppState::initialize_with_components(
            demo_settings(&primary.settings, paths),
            Some(primary.executor.clone()),
            None,
            // Never the primary hooks: nothing that happens in the demo is reported to them.
            Arc::new(NoopExtensionHooks),
        )
        .map_err(DemoError::Internal)?;
        let body_limit = state.settings.max_upload_bytes + BODY_LIMIT_SLACK_BYTES;
        // The primary router's security middleware already wraps every request that reaches
        // this router, so it is not added a second time here.
        let router = workspace_routes(state.clone()).layer(DefaultBodyLimit::max(body_limit));
        Ok(ActiveDemo {
            state,
            summary,
            router,
        })
    }

    async fn create(&self) -> Result<ActiveDemo, DemoError> {
        let primary = &self.inner.primary;
        let base = primary.settings.demo_dir.clone();
        remove_all(&base).map_err(DemoError::Internal)?;
        let paths = DemoPaths::new_generation(&base).map_err(DemoError::Internal)?;

        let registry = crate::sync_util::read_recovering(&primary.registry).clone();
        let disabled: HashSet<String> = {
            let conn = primary.db.lock();
            let mut stmt = conn
                .prepare("SELECT plugin_id FROM installed_plugins WHERE enabled = 0")
                .map_err(|e| {
                    DemoError::Internal(format!("Failed listing disabled plugins: {e}"))
                })?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| {
                DemoError::Internal(format!("Failed listing disabled plugins: {e}"))
            })?;
            rows.filter_map(Result::ok).collect()
        };

        let built = async {
            let copied = copy_compliance_packs(&registry, &disabled, &paths.plugins_dir)
                .map_err(DemoError::Internal)?;
            if copied == 0 {
                return Err(DemoError::NoPacks);
            }
            let mut demo = self.open(&paths, DemoSeedSummary::default())?;
            demo.summary = seed_demo_workspace(&demo.state)
                .await
                .map_err(DemoError::Internal)?;
            write_marker(&paths, &demo.summary).map_err(DemoError::Internal)?;
            Ok(demo)
        }
        .await;

        match built {
            Ok(demo) => {
                self.set_active(Some(demo.clone()));
                Ok(demo)
            }
            Err(err) => {
                let _ = remove_all(&base);
                Err(err)
            }
        }
    }

    /// The demo workspace, opened from disk or seeded if there is none yet.
    pub async fn ensure(&self) -> Result<ActiveDemo, DemoError> {
        self.available()?;
        let _guard = self.inner.lifecycle.lock().await;
        if let Some(demo) = self.loaded() {
            return Ok(demo);
        }
        if let Some((paths, summary)) = find_existing(&self.inner.primary.settings.demo_dir) {
            match self.open(&paths, summary) {
                Ok(demo) => {
                    self.set_active(Some(demo.clone()));
                    return Ok(demo);
                }
                Err(err) => {
                    tracing::warn!(
                        "Existing demo workspace could not be opened, reseeding: {err:?}"
                    );
                }
            }
        }
        self.create().await
    }

    /// Throw the demo workspace away and seed a new one.
    pub async fn reset(&self) -> Result<ActiveDemo, DemoError> {
        self.available()?;
        let _guard = self.inner.lifecycle.lock().await;
        self.set_active(None);
        self.create().await
    }

    /// Delete the demo workspace. Returns whether there was one.
    pub async fn remove(&self) -> Result<bool, DemoError> {
        self.available()?;
        let _guard = self.inner.lifecycle.lock().await;
        let base = self.inner.primary.settings.demo_dir.clone();
        let existed = self.loaded().is_some() || find_existing(&base).is_some();
        self.set_active(None);
        remove_all(&base).map_err(DemoError::Internal)?;
        Ok(existed)
    }

    /// Router of the demo workspace for an incoming request. A workspace left on disk by an
    /// earlier run is opened on first use; nothing is seeded from here.
    async fn demo_for_request(&self) -> Option<ActiveDemo> {
        if !self.enabled() {
            return None;
        }
        if let Some(demo) = self.loaded() {
            return Some(demo);
        }
        let _guard = self.inner.lifecycle.lock().await;
        if let Some(demo) = self.loaded() {
            return Some(demo);
        }
        let (paths, summary) = find_existing(&self.inner.primary.settings.demo_dir)?;
        let demo = self.open(&paths, summary).ok()?;
        self.set_active(Some(demo.clone()));
        Some(demo)
    }
}

/// Sends a request carrying `X-Sampati-Workspace: demo` to the demo workspace. Everything else,
/// and the demo management endpoints themselves, stay on the primary workspace.
pub async fn workspace_dispatch(
    State(manager): State<DemoManager>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    let wants_demo = req
        .headers()
        .get(WORKSPACE_HEADER)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("demo"));
    let path = req.uri().path();
    let is_management = path == "/v1/demo" || path.starts_with("/v1/demo/");
    if !wants_demo || is_management || req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    // The browser carries the demo session in its own HttpOnly
    // cookie. Present it to the demo workspace as the bearer token
    // its auth expects, unless the caller already sent one (API
    // clients). The primary session cookie stays in the header but
    // is never consulted once a bearer token is present, and the
    // demo signing key differs, so the two sessions cannot cross.
    if !req.headers().contains_key(header::AUTHORIZATION) {
        let (demo_token, from_cookie) = extract_bearer_or_cookie(req.headers(), DEMO_COOKIE_NAME);
        if from_cookie
            && let Some(token) = demo_token
            && let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}"))
        {
            req.headers_mut().insert(header::AUTHORIZATION, value);
        }
    }

    // The primary router has already matched this request and left its path parameters in the
    // request extensions. The demo router must match it from scratch, or a route with a path
    // parameter would see every parameter twice.
    req.extensions_mut().clear();

    match manager.demo_for_request().await {
        Some(demo) => {
            let reads_only = matches!(*req.method(), Method::GET | Method::HEAD);
            if !reads_only
                && DemoPaths::database_bytes(&demo.state.settings.database_path)
                    > DEMO_MAX_DATABASE_BYTES
            {
                return (
                    StatusCode::INSUFFICIENT_STORAGE,
                    Json(json!({ "detail": "The demo workspace is full. Reset the demo data to keep exploring." })),
                )
                    .into_response();
            }
            let mut router = demo.router;
            match router.call(req).await {
                Ok(resp) => resp,
                Err(never) => match never {},
            }
        }
        None => (
            StatusCode::GONE,
            Json(json!({ "detail": "The demo workspace is not available. Start the demo again." })),
        )
            .into_response(),
    }
}
