use std::{net::SocketAddr, sync::Arc};

use anyhow::{Context, bail};
use tracing::instrument;

use crate::{
    AppState,
    attachments::cleanup::spawn_cleanup_task,
    auth::{
        GitHubOAuthProvider, GoogleOAuthProvider, JwtService, OAuthHandoffService,
        OAuthTokenValidator, ProviderRegistry,
    },
    blob_store::BlobStore,
    config::RemoteServerConfig,
    db, digest,
    mail::{LoopsMailer, Mailer, NoopMailer},
    routes,
};

pub struct Server;

impl Server {
    #[instrument(
        name = "remote_server",
        skip(config),
        fields(listen_addr = %config.listen_addr)
    )]
    pub async fn run(config: RemoteServerConfig) -> anyhow::Result<()> {
        let pool = db::create_pool(&config.database_url)
            .await
            .context("failed to create postgres pool")?;

        db::migrate(&pool)
            .await
            .context("failed to run database migrations")?;

        let auth_config = config.auth.clone();
        let jwt = Arc::new(JwtService::new(auth_config.jwt_secret().clone()));

        let mut registry = ProviderRegistry::new();

        if let Some(github) = auth_config.github() {
            registry.register(GitHubOAuthProvider::new(
                github.client_id().to_string(),
                github.client_secret().clone(),
            )?);
        }

        if let Some(google) = auth_config.google() {
            registry.register(GoogleOAuthProvider::new(
                google.client_id().to_string(),
                google.client_secret().clone(),
            )?);
        }

        if registry.is_empty() && auth_config.local().is_none() {
            bail!("no OAuth providers configured");
        }

        let registry = Arc::new(registry);

        let handoff_service = Arc::new(OAuthHandoffService::new(
            pool.clone(),
            registry.clone(),
            jwt.clone(),
            auth_config.public_base_url().to_string(),
        ));

        let oauth_token_validator = Arc::new(OAuthTokenValidator::new(
            pool.clone(),
            registry.clone(),
            jwt.clone(),
        ));

        let loops_email_api_key = std::env::var("LOOPS_EMAIL_API_KEY")
            .ok()
            .filter(|api_key| !api_key.is_empty());

        let mailer: Arc<dyn Mailer> = match loops_email_api_key.clone() {
            Some(api_key) => {
                tracing::info!("Email service (Loops) configured");
                Arc::new(LoopsMailer::new(api_key))
            }
            _ => {
                tracing::info!(
                    "LOOPS_EMAIL_API_KEY not set. Email notifications (invitations, review updates) will be disabled."
                );
                Arc::new(NoopMailer)
            }
        };

        let server_public_base_url = config.server_public_base_url.clone().ok_or_else(|| {
            anyhow::anyhow!(
                "SERVER_PUBLIC_BASE_URL is not set. Please set it in your .env.remote file."
            )
        })?;

        let blob_store = BlobStore::new(
            pool.clone(),
            auth_config.jwt_secret(),
            &server_public_base_url,
        );

        let http_client = reqwest::Client::builder()
            .user_agent("VibeKanbanRemote/1.0")
            .build()
            .context("failed to create HTTP client")?;

        spawn_cleanup_task(pool.clone(), blob_store.clone());

        let digest_enabled = std::env::var("DIGEST_ENABLED")
            .map(|v| matches!(v.as_str(), "true" | "1"))
            .unwrap_or(false);

        if loops_email_api_key.is_some() && digest_enabled {
            digest::task::spawn_digest_task(
                pool.clone(),
                mailer.clone(),
                server_public_base_url.clone(),
            );
        } else if !digest_enabled {
            tracing::info!("Notification digest disabled (feature flag)");
        } else {
            tracing::info!("Notification digest disabled (no email provider configured)");
        }

        let state = AppState::new(
            pool.clone(),
            config.clone(),
            jwt,
            handoff_service,
            oauth_token_validator,
            mailer,
            server_public_base_url,
            http_client,
            blob_store,
        );

        let router = routes::router(state);
        let addr: SocketAddr = config
            .listen_addr
            .parse()
            .context("listen address is invalid")?;
        let tcp_listener = tokio::net::TcpListener::bind(addr)
            .await
            .context("failed to bind tcp listener")?;

        tracing::info!(%addr, "shared sync server listening");

        let make_service = router.into_make_service();

        axum::serve(tcp_listener, make_service)
            .await
            .context("shared sync server failure")?;

        Ok(())
    }
}
