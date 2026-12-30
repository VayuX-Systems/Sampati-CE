use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use sampati_core::ai::evals::run_all_evals;
use sampati_core::api::openapi::generate_openapi_spec;
use sampati_core::api::routes::auth_users::bootstrap_admin_in_db;
use sampati_core::api::{AppState, build_router, serve_with_shutdown};
use sampati_core::config::Settings;
use sampati_core::core::crypto::{KeyRing, rotate_all_secrets};
use sampati_core::core::plugin_loader::{discover_plugins, reconcile_compliance_plugins};
use sampati_core::core::webhooks::spawn_worker as spawn_webhook_worker;
use sampati_core::db::Database;
use sampati_core::worker::spawn_background_worker;

#[derive(Parser)]
#[command(
    name = "sampati-ce",
    version,
    about = "Sampati Community Edition core engine and HTTP server (AGPL-3.0-or-later)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the HTTP API server and background scheduler/worker
    Serve,
    /// Bootstrap initial organization, default entity, and admin user
    Bootstrap {
        #[arg(long)]
        org_name: String,
        #[arg(long)]
        entity_name: String,
        #[arg(long, default_value = "Technology")]
        industry: String,
        #[arg(long)]
        admin_email: String,
        #[arg(long)]
        admin_name: String,
        #[arg(long)]
        admin_password: String,
    },
    /// Discover plugins from SAMPATI_PLUGINS_DIR and reconcile compliance controls
    SyncPlugins {
        #[arg(long)]
        plugins_dir: Option<PathBuf>,
    },
    /// Re-encrypt all stored secrets with the primary key in SAMPATI_ENCRYPTION_KEYS
    RotateEncryptionKeys,
    /// Run synthetic AI redaction and policy-mapping retrieval evaluations
    RunAiEvals {
        #[arg(long, default_value = "evals")]
        evals_dir: PathBuf,
        #[arg(long)]
        plugins_dir: Option<PathBuf>,
    },
    /// Export deterministic OpenAPI 3.1 JSON specification
    ExportOpenapi {
        #[arg(long, default_value = "../docs/openapi.json")]
        out: PathBuf,
    },
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Commands::ExportOpenapi { out } => {
            let spec = generate_openapi_spec();
            let serialized = match serde_json::to_string_pretty(&spec) {
                Ok(s) => format!("{s}\n"),
                Err(e) => {
                    eprintln!("Failed serializing OpenAPI spec: {e}");
                    return ExitCode::FAILURE;
                }
            };
            if let Some(parent) = out.parent()
                && !parent.as_os_str().is_empty()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                eprintln!("Failed creating parent directory for OpenAPI: {e}");
                return ExitCode::FAILURE;
            }
            if let Err(e) = std::fs::write(&out, serialized) {
                eprintln!("Failed writing '{}': {e}", out.display());
                return ExitCode::FAILURE;
            }
            println!("OpenAPI specification exported to {}", out.display());
            ExitCode::SUCCESS
        }

        Commands::RunAiEvals {
            evals_dir,
            plugins_dir,
        } => {
            let resolved_plugins = plugins_dir
                .or_else(|| std::env::var("SAMPATI_PLUGINS_DIR").ok().map(PathBuf::from));
            match run_all_evals(&evals_dir, resolved_plugins.as_deref()) {
                Ok(report) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    );
                    if report.passed {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => {
                    eprintln!("AI evaluation run failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }

        Commands::SyncPlugins { plugins_dir } => {
            let settings = match Settings::from_env() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Configuration error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let dir = plugins_dir.unwrap_or(settings.plugins_dir);
            let db = match Database::open_configured(
                settings.database_url.as_deref(),
                &settings.database_path,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Database error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let registry = discover_plugins(&dir);
            let conn = db.lock();
            match reconcile_compliance_plugins(&conn, &registry) {
                Ok(summary) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).unwrap_or_default()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Plugin reconciliation failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }

        Commands::RotateEncryptionKeys => {
            let settings = match Settings::from_env() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Configuration error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let keyring = match KeyRing::from_entries(&settings.encryption_keys) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("Encryption key error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let db = match Database::open_configured(
                settings.database_url.as_deref(),
                &settings.database_path,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Database error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let conn = db.lock();
            match rotate_all_secrets(&conn, &keyring) {
                Ok(count) => {
                    println!(
                        "Rotated {count} encrypted secret(s) to primary key version '{}'",
                        keyring.primary_version()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Key rotation failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }

        Commands::Bootstrap {
            org_name,
            entity_name,
            industry,
            admin_email,
            admin_name,
            admin_password,
        } => {
            let settings = match Settings::from_env() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Configuration error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let db = match Database::open_configured(
                settings.database_url.as_deref(),
                &settings.database_path,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Database error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let conn = db.lock();
            match bootstrap_admin_in_db(
                &conn,
                &org_name,
                &entity_name,
                &industry,
                &admin_email,
                &admin_name,
                &admin_password,
            ) {
                Ok((user, _)) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&user).unwrap_or_default()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Bootstrap failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }

        Commands::Serve => {
            let settings = match Settings::from_env() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Configuration error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let bind_addr = settings.bind_addr.clone();
            let state = match AppState::initialize(settings, None) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Startup failure: {e}");
                    return ExitCode::FAILURE;
                }
            };

            let worker_handle = spawn_background_worker(state.worker_context());
            let webhook_handle = spawn_webhook_worker(state.db.clone(), state.keyring.clone());
            let app = build_router(state);

            let listener = match tokio::net::TcpListener::bind(&bind_addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("Failed binding HTTP listener on '{bind_addr}': {e}");
                    worker_handle.abort();
                    webhook_handle.abort();
                    return ExitCode::FAILURE;
                }
            };

            eprintln!("Sampati CE listening on http://{bind_addr}");
            let serve_res = serve_with_shutdown(listener, app, shutdown_signal()).await;

            worker_handle.abort();
            webhook_handle.abort();
            match serve_res {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Server error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
