//! `hura-cloud`: the service, configured by its environment (see
//! `hura_cloud::config`). Brings the database up to date, then serves until
//! told to stop.

use std::process::ExitCode;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hura-cloud: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config = hura_cloud::config::Config::from_env()?;
    let app_store = hura_cloud::app_store::AppStore::from_env(&config.apple_audience)?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await
        .map_err(|e| format!("could not reach the database: {e}"))?;
    hura_cloud::migrate(&db)
        .await
        .map_err(|e| format!("could not bring the database up to date: {e}"))?;

    hura_cloud::install_transport();
    if config.apns_key.is_none() {
        eprintln!("relay: HURA_CLOUD_APNS_KEY is not set, so no push reaches a phone");
    }
    let apns = Arc::new(hura_cloud::relay::apns::Apns::https(
        config.apns_key,
        config.apple_audience.clone(),
    ));
    let relay = match config.relay {
        Some(base) => hura_cloud::push::Relay::https(base),
        None => hura_cloud::push::Relay::Local {
            db: db.clone(),
            apns: apns.clone(),
        },
    };
    let state = Arc::new(hura_cloud::State {
        db,
        mail: config.mail,
        keys: config.keys,
        relay,
        apns,
        live: Default::default(),
        apple: hura_cloud::apple::Apple::new(config.apple_audience, config.apple_services_id),
        limits: hura_cloud::rate::Limits::new(config.client_ip_header),
        stripe: hura_cloud::billing::Stripe::from_env(),
        app_store,
        web: hura_cloud::web::Web::https(),
        url: config.url,
        setup: hura_cloud::new_setup_token(),
    });
    // The way into the setup page, while there is something to set up.
    match hura_cloud::needs_setup(&state).await {
        Ok(true) => eprintln!("setup: {}/setup?token={}", state.url, state.setup),
        Ok(false) => {}
        Err(e) => eprintln!("setup: could not tell whether anything needs it: {e:?}"),
    }
    tokio::spawn(hura_cloud::watch::run(state.clone()));
    tokio::spawn(hura_cloud::jira_filters::run(state.clone()));
    tokio::spawn(hura_cloud::relay::run(state.clone()));
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|e| format!("could not listen on {}: {e}", config.listen))?;
    eprintln!("hura-cloud: listening on {}", config.listen);
    axum::serve(
        listener,
        hura_cloud::app(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(stopped())
    .await
    .map_err(|e| e.to_string())
}

/// Ctrl-C, or the SIGTERM a container is stopped with.
async fn stopped() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("a SIGTERM handler");
        tokio::select! {
            _ = interrupt => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = interrupt.await;
}
