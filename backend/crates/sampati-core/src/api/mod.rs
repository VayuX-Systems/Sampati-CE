pub mod auth;
pub mod error;
pub mod middleware;
pub mod openapi;
pub mod routes;

use std::sync::{Arc, RwLock};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, patch, post, put};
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

pub fn build_router_with_extension_routes(state: AppState, extra_routes: Router) -> Router {
    let body_limit = state.settings.max_upload_bytes.max(55 * 1024 * 1024);

    Router::new()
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
        .route(
            "/v1/users",
            get(routes::auth_users::list_users).post(routes::auth_users::create_user),
        )
        .route("/v1/users/{id}", patch(routes::auth_users::update_user))
        // Overview, Frameworks, Controls
        .route("/v1/overview", get(routes::overview::overview))
        .route("/v1/frameworks", get(routes::overview::list_frameworks))
        .route("/v1/controls", get(routes::overview::list_controls))
        .route(
            "/v1/controls/{control_id}",
            get(routes::overview::get_control),
        )
        // Marketplace & Plugins
        .route("/v1/marketplace", get(routes::plugins::marketplace_index))
        .route(
            "/v1/marketplace/install",
            post(routes::plugins::marketplace_install),
        )
        .route("/v1/plugins/catalog", get(routes::plugins::catalog))
        .route(
            "/v1/plugins/catalog/{plugin_id}",
            patch(routes::plugins::toggle_installed_plugin)
                .delete(routes::plugins::uninstall_installed_plugin),
        )
        .route(
            "/v1/plugins/installed",
            get(routes::plugins::list_installed),
        )
        .route(
            "/v1/plugins/install",
            post(routes::plugins::install_archive),
        )
        .route(
            "/v1/plugins/install-yaml",
            post(routes::plugins::install_yaml),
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
            "/v1/evidence/manual/upload",
            post(routes::evidence::upload_manual_evidence),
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
        .with_state(state.clone())
        .merge(extra_routes)
        .layer(DefaultBodyLimit::max(body_limit))
        .layer(from_fn_with_state(
            state,
            middleware::security_and_cors_middleware,
        ))
}

pub async fn serve_with_shutdown(
    listener: tokio::net::TcpListener,
    router: Router,
    signal: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router)
        .with_graceful_shutdown(signal)
        .await
}
