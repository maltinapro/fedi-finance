//! Server startup and graceful shutdown (E01-02).

use std::{sync::Arc, time::Duration};

use fedifinance_common::Config;
use fedifinance_infra::{
    db,
    jobs::{JobQueue, Worker, register_builtin},
};
use tokio::{net::TcpListener, sync::watch};

use crate::{
    AppState, app,
    auth::{
        Verifier,
        admin::RauthyAdmin,
        http::HttpClient,
        service::{Outbound, TokenEndpoint},
    },
    banner,
};

/// Applies pending database migrations (the `migrate` command, also used as a Kubernetes job).
pub async fn migrate(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let pool = db::pool(&config.database)?;
    db::migrate(&pool).await?;
    pool.close().await;
    Ok(())
}

/// Runs the API (and, if enabled, the job worker) until SIGINT/SIGTERM.
pub async fn serve(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let Some(auth) = &config.auth else {
        return Err(
            "FEDIFINANCE_AUTH_ISSUER is required to serve the API (see docs/identity.md)".into(),
        );
    };
    tracing::info!(bind_addr = %config.http.bind_addr, issuer = %auth.issuer, "starting {}", banner());
    let pool = db::pool(&config.database)?;
    if config.database.migrate_on_start {
        tracing::info!("applying database migrations");
        db::migrate(&pool).await?;
    }

    let (stop, stopped) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        tracing::info!("shutdown requested");
        let _ = stop.send(true);
    });

    let http = HttpClient::new();
    let federation = match &config.federation {
        Some(federation) => {
            let mut federation =
                crate::federation::Federation::new(federation, http.clone(), pool.clone())?;
            if let Some(mail) = &config.mail {
                federation = federation.with_mailer(Arc::new(crate::mail::SmtpMailer::new(mail)?));
            }
            // Creates the signing key at the first start and fails early if it cannot be opened (wrong encryption key).
            federation.keys.active().await?;
            Some(Arc::new(federation))
        }
        None => None,
    };

    let worker = config.jobs.worker_enabled.then(|| {
        let worker = Worker::new(JobQueue::new(pool.clone()), config.jobs.poll_interval);
        let mut worker = register_builtin(worker, pool.clone());
        if let Some(federation) = &federation {
            worker = federation.register_delivery(worker);
        }
        let mut stopped = stopped.clone();
        tokio::spawn(worker.run(async move {
            let _ = stopped.wait_for(|stop| *stop).await;
        }))
    });

    let listener = TcpListener::bind(config.http.bind_addr).await?;
    let mut state = AppState::new(pool.clone())
        .with_auth(Arc::new(Verifier::new(auth)))
        .with_outbound(Arc::new(Outbound::new(
            &http,
            Arc::new(TokenEndpoint::from_config(http.clone(), auth)),
            &config.outbound,
        )));
    if let Some(url) = &config.outbound.vies_url {
        state = state.with_vies(Arc::new(crate::vat::Vies::new(http.clone(), url.clone())));
    } else {
        tracing::info!("FEDIFINANCE_VIES_URL is not set: VAT ids are checked without VIES");
    }
    if let Some(storage) = &config.storage {
        state = state.with_data_store(Arc::new(crate::storage::DataStore::new(
            http.clone(),
            storage,
        )));
    } else {
        tracing::info!(
            "FEDIFINANCE_S3_ENDPOINT is not set: logo and signature uploads are disabled"
        );
    }
    if let Some(federation) = federation {
        state = state.with_federation(federation);
    } else {
        tracing::info!(
            "FEDIFINANCE_FEDERATION_DOMAIN is not set: the federation endpoints are disabled"
        );
    }
    if let Some(key) = &auth.admin_api_key {
        state = state.with_admin(Arc::new(RauthyAdmin::new(
            http,
            auth.admin_url.clone(),
            key,
        )));
    } else {
        tracing::warn!("FEDIFINANCE_AUTH_ADMIN_API_KEY is not set: user management is disabled");
    }
    let router = app(state, &config.http);
    let mut stopped_for_server = stopped.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = stopped_for_server.wait_for(|stop| *stop).await;
        })
        .await?;

    if let Some(worker) = worker {
        let _ = tokio::time::timeout(Duration::from_secs(30), worker).await;
    }
    pool.close().await;
    tracing::info!("stopped");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
