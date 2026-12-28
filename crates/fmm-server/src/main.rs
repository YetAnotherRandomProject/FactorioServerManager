//! Serveur manager Factorio (voir docs/PLAN.md).
//!
//! Ne vise que Linux (service systemd ou conteneur Docker) : il n'existe pas de serveur
//! headless officiel pour Windows. Sous Windows, le binaire compile en stub pour que
//! l'IDE et `cargo check --workspace` fonctionnent sur le poste de développement.

#[cfg(unix)]
mod alerts;
#[cfg(unix)]
mod api;
#[cfg(unix)]
mod auth;
#[cfg(unix)]
mod backups;
#[cfg(unix)]
mod bench;
#[cfg(unix)]
mod extra;
#[cfg(unix)]
mod feed;
#[cfg(unix)]
mod game;
#[cfg(unix)]
mod gamefiles;
#[cfg(unix)]
mod headless;
#[cfg(unix)]
mod icons;
#[cfg(unix)]
mod jobs;
#[cfg(unix)]
mod mediacheck;
#[cfg(unix)]
mod metrics;
#[cfg(unix)]
mod modcheck;
#[cfg(unix)]
mod modinfo;
#[cfg(unix)]
mod modtest;
#[cfg(unix)]
mod notify;
#[cfg(unix)]
mod players;
#[cfg(unix)]
mod plugins;
#[cfg(unix)]
mod probe;
#[cfg(unix)]
mod rcon;
#[cfg(unix)]
mod remote;
#[cfg(unix)]
mod saves;
#[cfg(unix)]
mod state;
#[cfg(unix)]
mod upgrade;
#[cfg(unix)]
mod surfaces;
#[cfg(unix)]
mod worldmap;

#[cfg(unix)]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    fmm_core::set_logger(|m| tracing::info!("{m}"));
    let app = state::load(state::Config::from_env())?;
    feed::spawn(app.clone());
    players::spawn(app.clone());
    backups::spawn_scheduler(app.clone());
    headless::spawn_checker(app.clone());
    worldmap::spawn_keeper(app.clone());
    plugins::start_all(&app);
    metrics::spawn(app.clone());
    api::serve(app).await?;
    // Sortie immédiate : un téléchargement en cours (tâche bloquante) retiendrait le processus.
    std::process::exit(0)
}

#[cfg(not(unix))]
fn main() {
    eprintln!(
        "fmm-server {} : plateforme non supportée. Sous Windows, utilisez l'image Docker \
         (Docker Desktop) : voir docs/PLAN.md.",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(1);
}
