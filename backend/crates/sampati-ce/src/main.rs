use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use sampati_core::ai::evals::run_all_evals;
use sampati_core::api::openapi::generate_openapi_spec;
use sampati_core::api::routes::auth_users::{bootstrap_admin_in_db, reset_admin_password_in_db};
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
    /// Reset the admin password locally (owner recovery). The new password
    /// is read from a hidden prompt or --password-file, never from a
    /// command-line argument, so it stays out of shell history and
    /// process listings. Requires access to this server/container and
    /// its database; there is no network reset path.
    ResetAdminPassword {
        /// Admin email to reset (only needed if several admins exist)
        #[arg(long)]
        email: Option<String>,
        /// Read the new password from this file instead of prompting
        /// (keep the file owner-readable only, delete it afterwards)
        #[arg(long)]
        password_file: Option<PathBuf>,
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

/// Read a password without it ever appearing in argv: from a file, or
/// from stdin with terminal echo disabled where the platform allows.
fn read_new_password(password_file: Option<&std::path::Path>) -> Result<String, String> {
    use std::io::{BufRead, IsTerminal, Write};
    if let Some(path) = password_file {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed reading password file '{}': {e}", path.display()))?;
        let password = raw.trim_end_matches(['\r', '\n']).to_string();
        if password.is_empty() {
            return Err("Password file is empty".to_string());
        }
        return Ok(password);
    }
    let stdin = std::io::stdin();
    let interactive = stdin.is_terminal();
    // Best-effort echo suppression on Unix; the password is still never
    // in argv or shell history either way.
    #[cfg(unix)]
    let echo_disabled = interactive
        && std::process::Command::new("stty")
            .arg("-echo")
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
    #[cfg(not(unix))]
    let echo_disabled = false;
    let restore_echo = |disabled: bool| {
        if disabled {
            #[cfg(unix)]
            {
                let _ = std::process::Command::new("stty").arg("echo").status();
            }
            eprintln!();
        }
    };
    let mut lines = stdin.lock().lines();
    let mut read_one = |prompt: &str| -> Result<String, String> {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
        match lines.next() {
            Some(Ok(line)) => Ok(line.trim_end_matches(['\r', '\n']).to_string()),
            Some(Err(e)) => Err(format!("Failed reading password: {e}")),
            None => Err("No password provided on stdin".to_string()),
        }
    };
    let first = read_one("New admin password (min 10 characters): ");
    restore_echo(echo_disabled);
    let first = first?;
    if first.is_empty() {
        return Err("Password must not be empty".to_string());
    }
    if interactive {
        #[cfg(unix)]
        let echo_disabled = std::process::Command::new("stty")
            .arg("-echo")
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
        #[cfg(not(unix))]
        let echo_disabled = false;
        let second = read_one("Confirm new admin password: ");
        restore_echo(echo_disabled);
        if second? != first {
            return Err("Passwords do not match; nothing was changed".to_string());
        }
    }
    Ok(first)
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
            let db = match Database::open(&settings.database_path) {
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
            let db = match Database::open(&settings.database_path) {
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
            let db = match Database::open(&settings.database_path) {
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

        Commands::ResetAdminPassword {
            email,
            password_file,
        } => {
            let new_password = match read_new_password(password_file.as_deref()) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Password reset failed: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let settings = match Settings::from_env() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Configuration error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let db = match Database::open(&settings.database_path) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Database error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let conn = db.lock();
            match reset_admin_password_in_db(&conn, email.as_deref(), &new_password) {
                Ok(user) => {
                    println!(
                        "Admin password reset for {}. All existing sessions have been revoked; sign in with the new password.",
                        user.email
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Password reset failed: {e}");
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
