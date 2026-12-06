use std::env;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use secrecy::SecretString;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct RemoteServerConfig {
    pub database_url: String,
    pub listen_addr: String,
    pub server_public_base_url: Option<String>,
    pub auth: AuthConfig,
    pub refresh_token_overlap_secs: i64,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("environment variable `{0}` is not set")]
    MissingVar(&'static str),
    #[error("invalid value for environment variable `{0}`")]
    InvalidVar(&'static str),
    #[error("no OAuth providers configured")]
    NoOAuthProviders,
}

impl RemoteServerConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        let database_url = env::var("SERVER_DATABASE_URL")
            .or_else(|_| env::var("DATABASE_URL"))
            .map_err(|_| ConfigError::MissingVar("SERVER_DATABASE_URL"))?;

        let listen_addr =
            env::var("SERVER_LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8081".to_string());

        let server_public_base_url = env::var("SERVER_PUBLIC_BASE_URL").ok();

        let auth = AuthConfig::from_env()?;

        let refresh_token_overlap_secs = env::var("REFRESH_TOKEN_OVERLAP_SECS")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value >= 0 && *value <= 300)
            .unwrap_or(60);

        Ok(Self {
            database_url,
            listen_addr,
            server_public_base_url,
            auth,
            refresh_token_overlap_secs,
        })
    }
}

#[derive(Debug, Clone)]
pub struct OAuthProviderConfig {
    client_id: String,
    client_secret: SecretString,
}

impl OAuthProviderConfig {
    fn new(client_id: String, client_secret: SecretString) -> Self {
        Self {
            client_id,
            client_secret,
        }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub fn client_secret(&self) -> &SecretString {
        &self.client_secret
    }
}

#[derive(Debug, Clone)]
pub struct LocalAuthConfig {
    email: String,
    password: SecretString,
}

impl LocalAuthConfig {
    fn from_env() -> Result<Option<Self>, ConfigError> {
        let email = env::var("SELF_HOST_LOCAL_AUTH_EMAIL")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let password = env::var("SELF_HOST_LOCAL_AUTH_PASSWORD")
            .ok()
            .filter(|v| !v.is_empty());

        let (email, password) = match (email, password) {
            (None, None) => return Ok(None),
            (Some(email), Some(password)) => (email, password),
            (None, Some(_)) => return Err(ConfigError::MissingVar("SELF_HOST_LOCAL_AUTH_EMAIL")),
            (Some(_), None) => {
                return Err(ConfigError::MissingVar("SELF_HOST_LOCAL_AUTH_PASSWORD"));
            }
        };

        Ok(Some(Self {
            email,
            password: SecretString::new(password.into()),
        }))
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn password(&self) -> &SecretString {
        &self.password
    }
}

/// Emails allowed to sign in (`ALLOWED_EMAILS`, comma separated). Anyone
/// else is turned away at login, and existing sessions stop working once an
/// email is removed.
#[derive(Debug, Clone)]
pub struct AllowedEmails(Vec<String>);

impl AllowedEmails {
    fn from_env() -> Result<Self, ConfigError> {
        let raw = env::var("ALLOWED_EMAILS").unwrap_or_default();
        let emails = Self::parse(&raw);
        if emails.0.is_empty() {
            return Err(ConfigError::MissingVar("ALLOWED_EMAILS"));
        }
        Ok(emails)
    }

    pub fn parse(raw: &str) -> Self {
        Self(
            raw.split(',')
                .map(|email| email.trim().to_lowercase())
                .filter(|email| !email.is_empty())
                .collect(),
        )
    }

    pub fn contains(&self, email: &str) -> bool {
        let email = email.trim().to_lowercase();
        self.0.contains(&email)
    }
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    allowed_emails: AllowedEmails,
    github: Option<OAuthProviderConfig>,
    google: Option<OAuthProviderConfig>,
    local: Option<LocalAuthConfig>,
    jwt_secret: SecretString,
    public_base_url: String,
}

impl AuthConfig {
    fn from_env() -> Result<Self, ConfigError> {
        let jwt_secret = env::var("VIBEKANBAN_REMOTE_JWT_SECRET")
            .map_err(|_| ConfigError::MissingVar("VIBEKANBAN_REMOTE_JWT_SECRET"))?;
        validate_jwt_secret(&jwt_secret)?;
        let jwt_secret = SecretString::new(jwt_secret.into());

        let github = match env::var("GITHUB_OAUTH_CLIENT_ID") {
            Ok(client_id) if !client_id.is_empty() => {
                let client_secret = env::var("GITHUB_OAUTH_CLIENT_SECRET")
                    .map_err(|_| ConfigError::MissingVar("GITHUB_OAUTH_CLIENT_SECRET"))?;
                Some(OAuthProviderConfig::new(
                    client_id,
                    SecretString::new(client_secret.into()),
                ))
            }
            _ => None,
        };

        let google = match env::var("GOOGLE_OAUTH_CLIENT_ID") {
            Ok(client_id) if !client_id.is_empty() => {
                let client_secret = env::var("GOOGLE_OAUTH_CLIENT_SECRET")
                    .map_err(|_| ConfigError::MissingVar("GOOGLE_OAUTH_CLIENT_SECRET"))?;
                Some(OAuthProviderConfig::new(
                    client_id,
                    SecretString::new(client_secret.into()),
                ))
            }
            _ => None,
        };

        let local = LocalAuthConfig::from_env()?;
        let allowed_emails = AllowedEmails::from_env()?;
        if let Some(local) = &local
            && !allowed_emails.contains(local.email())
        {
            return Err(ConfigError::InvalidVar("SELF_HOST_LOCAL_AUTH_EMAIL"));
        }

        if github.is_none() && google.is_none() && local.is_none() {
            return Err(ConfigError::NoOAuthProviders);
        }

        let public_base_url =
            env::var("SERVER_PUBLIC_BASE_URL").unwrap_or_else(|_| "http://localhost:8081".into());

        Ok(Self {
            allowed_emails,
            github,
            google,
            local,
            jwt_secret,
            public_base_url,
        })
    }

    pub fn allowed_emails(&self) -> &AllowedEmails {
        &self.allowed_emails
    }

    pub fn github(&self) -> Option<&OAuthProviderConfig> {
        self.github.as_ref()
    }

    pub fn google(&self) -> Option<&OAuthProviderConfig> {
        self.google.as_ref()
    }

    pub fn local(&self) -> Option<&LocalAuthConfig> {
        self.local.as_ref()
    }

    pub fn jwt_secret(&self) -> &SecretString {
        &self.jwt_secret
    }

    pub fn public_base_url(&self) -> &str {
        &self.public_base_url
    }
}

fn validate_jwt_secret(secret: &str) -> Result<(), ConfigError> {
    let decoded = BASE64_STANDARD
        .decode(secret.as_bytes())
        .map_err(|_| ConfigError::InvalidVar("VIBEKANBAN_REMOTE_JWT_SECRET"))?;

    if decoded.len() < 32 {
        return Err(ConfigError::InvalidVar("VIBEKANBAN_REMOTE_JWT_SECRET"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::AllowedEmails;

    #[test]
    fn allowlist_ignores_case_and_spaces() {
        let allowed = AllowedEmails::parse(" Me@Example.com , friend@example.com,,");
        assert!(allowed.contains("me@example.com"));
        assert!(allowed.contains("FRIEND@example.com "));
        assert!(!allowed.contains("someone@example.com"));
        assert!(!AllowedEmails::parse("").contains(""));
    }
}
