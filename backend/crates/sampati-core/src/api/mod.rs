pub mod auth;
pub mod demo;
pub mod error;
pub mod middleware;
pub mod openapi;
pub mod pagination;
pub mod routes;

use std::sync::{Arc, RwLock};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, patch, post, put};

use crate::api::demo::DemoManager;
use tokio::sync::Notify;

use crate::config::Settings;
use crate::core::crypto::KeyRing;
use crate::core::extensions::{AppExtensionHooks, NoopExtensionHooks};
use crate::core::plugin_installer::sync_installed_plugins_table;
use crate::core::plugin_loader::{
    PluginExecutor, PluginRegistry, SubprocessPluginExecutor, discover_plugins,
    reconcile_compliance_plugins,
};
use crate::core::rate_limit::LoginRateLimiter;
use crate::core::storage::{LocalFilesystemStorage, StorageBackend};
use crate::db::Database;
use crate::telemetry::MetricsRegistry;
use crate::worker::WorkerContext;

#[derive(Clone)]
pub struct AppState {
    pub settings: Settings,
    pub db: Database,
    pub keyring: KeyRing,
    pub storage: Arc<dyn StorageBackend>,
    pub registry: Arc<RwLock<PluginRegistry>>,
    pub executor: Arc<dyn PluginExecutor>,
    pub extensions: Arc<dyn AppExtensionHooks>,
    pub rate_limiter: LoginRateLimiter,
    pub metrics: MetricsRegistry,
    pub worker_notify: Arc<Notify>,
}

impl AppState {
    pub fn initialize(
        settings: Settings,
        executor: Option<Arc<dyn PluginExecutor>>,
    ) -> Result<Self, String> {
        Self::initialize_with_components(settings, executor, None, Arc::new(NoopExtensionHooks))
    }

    pub fn initialize_with_extensions(
        settings: Settings,
        executor: Option<Arc<dyn PluginExecutor>>,
        extensions: Arc<dyn AppExtensionHooks>,
    ) -> Result<Self, String> {
        Self::initialize_with_components(settings, executor, None, extensions)
    }

    pub fn initialize_with_components(
        settings: Settings,
        executor: Option<Arc<dyn PluginExecutor>>,
        custom_storage: Option<Arc<dyn StorageBackend>>,
        extensions: Arc<dyn AppExtensionHooks>,
    ) -> Result<Self, String> {
        let db = if settings.database_path.as_os_str() == ":memory:" {
            Database::open_in_memory()?
        } else {
            Database::open(&settings.database_path)?
        };
        let keyring = KeyRing::from_entries(&settings.encryption_keys)?;
        let storage: Arc<dyn StorageBackend> = match custom_storage {
            Some(s) => s,
            None => Arc::new(LocalFilesystemStorage::new(settings.storage_dir.clone())?),
        };
        let registry = discover_plugins(&settings.plugins_dir);
        {
            let conn = db.lock();
            sync_installed_plugins_table(&settings.plugins_dir, &conn, &registry)?;
            crate::core::common_controls::sync_bundle(&conn)?;
            crate::core::citation::seed_framework_metadata(&conn)?;
            reconcile_compliance_plugins(&conn, &registry)?;
        }

        let exec = executor.unwrap_or_else(|| Arc::new(SubprocessPluginExecutor::default()));

        Ok(Self {
            settings,
            db,
            keyring,
            storage,
            registry: Arc::new(RwLock::new(registry)),
            executor: exec,
            extensions,
            rate_limiter: LoginRateLimiter::new(),
            metrics: MetricsRegistry::default(),
            worker_notify: Arc::new(Notify::new()),
        })
    }

    pub fn worker_context(&self) -> WorkerContext {
        WorkerContext {
            db: self.db.clone(),
            keyring: self.keyring.clone(),
            registry: self.registry.clone(),
            executor: self.executor.clone(),
            extensions: self.extensions.clone(),
            notify: self.worker_notify.clone(),
            scheduler_enabled: self.settings.scheduler_enabled,
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    build_router_with_extension_routes(state, Router::new())
}

/// Body limit for ordinary JSON APIs. Real JSON payloads here are small
/// (forms, config, triage); 1 MiB is generous headroom.
pub const JSON_BODY_LIMIT_BYTES: usize = 1024 * 1024;
/// Multipart framing slack on top of the configured upload cap.
pub const UPLOAD_BODY_SLACK_BYTES: usize = 64 * 1024;
/// Body limit for plugin archive installation only: the installer accepts
/// archives up to 50 MiB unpacked-checked (`MAX_ARCHIVE_BYTES`), plus
/// multipart framing. This limit applies to that one route, not the API.
pub const ARCHIVE_BODY_LIMIT_BYTES: usize = 55 * 1024 * 1024;

pub fn build_router_with_extension_routes(state: AppState, extra_routes: Router) -> Router {
    let demo = DemoManager::new(state.clone());

    let demo_routes = Router::new()
        .route(
            "/v1/demo",
            get(routes::demo::status).delete(routes::demo::remove),
        )
        .route("/v1/demo/start", post(routes::demo::start))
        .route("/v1/demo/reset", post(routes::demo::reset))
        .with_state(demo.clone());

    workspace_routes(state.clone())
        .merge(demo_routes)
        .merge(extra_routes)
        // Requests that ask for the demo workspace are answered by its own router and state.
        .layer(from_fn_with_state(demo, demo::workspace_dispatch))
        .layer(from_fn_with_state(
            state,
            middleware::security_and_cors_middleware,
        ))
}

/// The API of one workspace, bound to that workspace's state. Used for the primary workspace
/// and, with separate state, for the demo workspace.
pub(crate) fn workspace_routes(state: AppState) -> Router {
    // Per-route-class body limits (no global floor): JSON APIs get a small
    // limit, evidence/YAML uploads follow the configured upload cap, and
    // only plugin archive installation gets the large archive limit. In the
    // demo workspace every class is capped by the demo upload cap.
    let upload_limit = state.settings.max_upload_bytes + UPLOAD_BODY_SLACK_BYTES;
    let archive_limit = if state.settings.demo_workspace {
        upload_limit
    } else {
        ARCHIVE_BODY_LIMIT_BYTES
    };
    let upload_routes = Router::new()
        .route(
            "/v1/plugins/install-yaml",
            post(routes::plugins::install_yaml),
        )
        .route(
            "/v1/evidence/manual/upload",
            post(routes::evidence::upload_manual_evidence),
        )
        .layer(DefaultBodyLimit::max(upload_limit));
    let archive_routes = Router::new()
        .route(
            "/v1/plugins/install",
            post(routes::plugins::install_archive),
        )
        .layer(DefaultBodyLimit::max(archive_limit));
    let json_routes = Router::new()
        // Health & Metrics
        .route("/healthz", get(routes::health::healthz))
        .route("/readyz", get(routes::health::readyz))
        .route("/metrics", get(routes::health::metrics))
        // Auth & Users
        .route("/v1/auth/status", get(routes::auth_users::auth_status))
        .route("/v1/auth/bootstrap", post(routes::auth_users::bootstrap))
        .route("/v1/auth/login", post(routes::auth_users::login))
        .route("/v1/auth/logout", post(routes::auth_users::logout))
        .route(
            "/v1/auth/change-password",
            post(routes::auth_users::change_password),
        )
        .route("/v1/auth/me", get(routes::auth_users::me))
        .route("/v1/auth/sessions", get(routes::auth_users::list_sessions))
        .route(
            "/v1/auth/sessions/revoke-all",
            post(routes::auth_users::revoke_all_sessions),
        )
        .route(
            "/v1/auth/sessions/{id}",
            axum::routing::delete(routes::auth_users::revoke_session),
        )
        .route(
            "/v1/organization",
            get(routes::auth_users::get_organization_profile)
                .put(routes::auth_users::update_organization_profile),
        )
        .route(
            "/v1/api-keys",
            get(routes::public::list_keys).post(routes::public::create_key),
        )
        .route(
            "/v1/api-keys/{id}",
            axum::routing::delete(routes::public::revoke_key),
        )
        .route(
            "/v1/webhooks",
            get(routes::webhooks::list).post(routes::webhooks::create),
        )
        .route(
            "/v1/webhooks/{id}",
            axum::routing::delete(routes::webhooks::disable),
        )
        .route(
            "/v1/webhooks/{id}/deliveries",
            get(routes::webhooks::deliveries),
        )
        .route(
            "/v1/webhook-deliveries/{id}/attempts",
            get(routes::webhooks::attempts),
        )
        .route("/v1/public/controls", get(routes::public::controls))
        .route("/v1/public/controls/{id}", get(routes::public::control))
        .route("/v1/public/findings", get(routes::public::findings))
        .route("/v1/public/findings/{id}", get(routes::public::finding))
        .route("/v1/public/evidence", get(routes::public::evidence))
        .route(
            "/v1/public/evidence/{id}",
            get(routes::public::evidence_one),
        )
        .route(
            "/v1/public/evidence/manual",
            get(routes::public::manual_evidence),
        )
        .route(
            "/v1/public/evidence/manual/{id}",
            get(routes::public::manual_evidence_one),
        )
        .route("/v1/public/posture", get(routes::public::posture))
        .route(
            "/v1/public/posture/history",
            get(routes::public::posture_history),
        )
        .route(
            "/v1/users",
            get(routes::auth_users::list_users).post(routes::auth_users::create_user),
        )
        .route("/v1/users/{id}", patch(routes::auth_users::update_user))
        // Overview, Frameworks, Controls
        .route("/v1/overview", get(routes::overview::overview))
        .route(
            "/v1/overview/focus-framework",
            put(routes::overview::set_focus_framework),
        )
        .route("/v1/frameworks", get(routes::overview::list_frameworks))
        .route(
            "/v1/posture/history",
            get(routes::overview::posture_history),
        )
        .route("/v1/controls", get(routes::overview::list_controls))
        .route(
            "/v1/controls/summary",
            get(routes::overview::controls_summary),
        )
        .route(
            "/v1/controls/{control_id}",
            get(routes::overview::get_control),
        )
        .route(
            "/v1/controls/{control_id}/evidence-guidance",
            get(routes::setup::control_evidence_guidance),
        )
        // Guided first evidence: checklist + bundled local collector
        .route(
            "/v1/setup/first-evidence",
            get(routes::setup::first_evidence_checklist),
        )
        .route(
            "/v1/setup/local-collector/collect",
            post(routes::setup::collect_local),
        )
        // Common control layer
        .route(
            "/v1/common-controls",
            get(routes::common_controls::list_common_controls),
        )
        .route(
            "/v1/common-controls/posture",
            get(routes::common_controls::common_control_posture),
        )
        .route(
            "/v1/common-controls/review-queue",
            get(routes::common_controls::list_review_queue_handler),
        )
        .route(
            "/v1/common-controls/review-queue/{id}/resolve",
            post(routes::common_controls::resolve_review_queue_handler),
        )
        .route(
            "/v1/common-controls/{id}",
            get(routes::common_controls::get_common_control),
        )
        .route(
            "/v1/frameworks/metadata",
            get(routes::common_controls::list_framework_metadata_handler),
        )
        // Marketplace & Plugins
        .route("/v1/marketplace", get(routes::plugins::marketplace_index))
        .route(
            "/v1/marketplace/install",
            post(routes::plugins::marketplace_install),
        )
        .route("/v1/plugins/catalog", get(routes::plugins::catalog))
        .route(
            "/v1/applicability/packs",
            get(routes::plugins::applicability_packs),
        )
        .route(
            "/v1/plugins/catalog/{plugin_id}",
            patch(routes::plugins::toggle_installed_plugin)
                .delete(routes::plugins::uninstall_installed_plugin),
        )
        .route(
            "/v1/plugins/installed",
            get(routes::plugins::list_installed),
        )
        .route("/v1/plugins/sync", post(routes::plugins::sync))
        .route(
            "/v1/plugins/instances",
            get(routes::plugins::list_instances).post(routes::plugins::create_instance),
        )
        .route(
            "/v1/plugins/instances/{id}",
            patch(routes::plugins::update_instance).delete(routes::plugins::delete_instance),
        )
        .route(
            "/v1/plugins/instances/{id}/rotate-secret",
            post(routes::plugins::rotate_secret),
        )
        .route(
            "/v1/plugins/instances/{id}/test",
            post(routes::plugins::test_instance),
        )
        .route(
            "/v1/plugins/instances/{id}/collect",
            post(routes::plugins::collect_instance),
        )
        // Evidence
        .route("/v1/evidence", get(routes::evidence::list_evidence))
        .route(
            "/v1/evidence/manual",
            get(routes::evidence::list_manual_evidence)
                .post(routes::evidence::create_manual_evidence),
        )
        .route(
            "/v1/evidence/manual/{id}/download",
            get(routes::evidence::download_manual_evidence),
        )
        .route("/v1/evidence/{id}", get(routes::evidence::get_evidence))
        // Findings
        .route("/v1/findings", get(routes::findings::list_findings))
        .route(
            "/v1/findings/evaluate",
            post(routes::findings::evaluate_all),
        )
        .route(
            "/v1/findings/{id}",
            get(routes::findings::get_finding).patch(routes::findings::update_finding),
        )
        .route(
            "/v1/findings/{id}/recheck",
            post(routes::findings::recheck_finding),
        )
        // Exports, Jobs, Audit
        .route(
            "/v1/exports",
            get(routes::exports_jobs::list_exports).post(routes::exports_jobs::create_export),
        )
        .route(
            "/v1/exports/preview",
            post(routes::exports_jobs::preview_export_handler),
        )
        .route(
            "/v1/exports/{id}",
            axum::routing::delete(routes::exports_jobs::delete_export),
        )
        .route(
            "/v1/exports/{id}/download",
            get(routes::exports_jobs::download_export),
        )
        .route("/v1/jobs", get(routes::exports_jobs::list_jobs))
        .route(
            "/v1/audit-events",
            get(routes::exports_jobs::list_audit_events),
        )
        // AI Assistant
        .route("/v1/ai/status", get(routes::ai::status))
        .route("/v1/ai/config", put(routes::ai::update_config))
        .route("/v1/ai/redact-preview", post(routes::ai::redact_preview))
        .route(
            "/v1/ai/explain-finding/{id}",
            post(routes::ai::explain_finding_handler),
        )
        .route(
            "/v1/ai/suggest-mappings",
            post(routes::ai::suggest_mappings_handler),
        )
        .layer(DefaultBodyLimit::max(JSON_BODY_LIMIT_BYTES));
    json_routes
        .merge(upload_routes)
        .merge(archive_routes)
        .with_state(state)
}

pub async fn serve_with_shutdown(
    listener: tokio::net::TcpListener,
    router: Router,
    signal: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(signal)
    .await
}
