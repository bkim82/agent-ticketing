//! Attachment file storage in Postgres.
//!
//! Files live in the `blob_data` table, keyed by blob path. The browser
//! uploads and downloads them through short-lived signed URLs on this server
//! (`/v1/blobs/...`), the same way it used signed storage URLs before, so
//! `<img>` tags and uploads work without an `Authorization` header.
//!
//! Files are capped at [`MAX_BLOB_SIZE`] so a whole upload fits in one
//! serverless request body.

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::AppState;

/// Largest file accepted, in bytes. Serverless hosts cap request bodies at
/// about 4.5 MB, so files must stay below that.
pub const MAX_BLOB_SIZE: i64 = 4 * 1024 * 1024;

const UPLOAD_URL_TTL_MINUTES: i64 = 15;
const READ_URL_TTL_MINUTES: i64 = 10;

#[derive(Debug, thiserror::Error)]
pub enum BlobStoreError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("blob not found: {0}")]
    NotFound(String),
}

#[derive(Debug, Clone)]
pub struct PresignedUpload {
    pub upload_url: String,
    pub blob_path: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct BlobStore {
    pool: PgPool,
    signing_key: [u8; 32],
    public_base_url: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UrlKind {
    Upload,
    Read,
}

impl UrlKind {
    fn as_str(self) -> &'static str {
        match self {
            UrlKind::Upload => "upload",
            UrlKind::Read => "read",
        }
    }
}

impl BlobStore {
    pub fn new(pool: PgPool, secret: &SecretString, public_base_url: &str) -> Self {
        // Separate key from the JWT key, derived from the same secret.
        let mut hasher = Sha256::new();
        hasher.update(b"vibe-kanban-blob-url:");
        hasher.update(secret.expose_secret().as_bytes());
        let signing_key: [u8; 32] = hasher.finalize().into();

        Self {
            pool,
            signing_key,
            public_base_url: public_base_url.trim_end_matches('/').to_string(),
        }
    }

    fn sign(&self, kind: UrlKind, blob_path: &str, expires: i64) -> String {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.signing_key).expect("HMAC accepts any key length");
        mac.update(kind.as_str().as_bytes());
        mac.update(b"\n");
        mac.update(blob_path.as_bytes());
        mac.update(b"\n");
        mac.update(expires.to_string().as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    fn verify(&self, kind: UrlKind, query: &SignedQuery) -> bool {
        if query.exp < Utc::now().timestamp() {
            return false;
        }
        let Ok(signature) = URL_SAFE_NO_PAD.decode(&query.sig) else {
            return false;
        };
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.signing_key).expect("HMAC accepts any key length");
        mac.update(kind.as_str().as_bytes());
        mac.update(b"\n");
        mac.update(query.path.as_bytes());
        mac.update(b"\n");
        mac.update(query.exp.to_string().as_bytes());
        mac.verify_slice(&signature).is_ok()
    }

    fn signed_url(&self, kind: UrlKind, blob_path: &str, expires_at: DateTime<Utc>) -> String {
        let exp = expires_at.timestamp();
        let sig = self.sign(kind, blob_path, exp);
        let mut url = url::Url::parse(&format!(
            "{}/v1/blobs/{}",
            self.public_base_url,
            kind.as_str()
        ))
        .expect("public base URL is a valid URL");
        url.query_pairs_mut()
            .append_pair("path", blob_path)
            .append_pair("exp", &exp.to_string())
            .append_pair("sig", &sig);
        url.to_string()
    }

    pub fn create_upload_url(&self, blob_path: &str) -> PresignedUpload {
        let expires_at = Utc::now() + Duration::minutes(UPLOAD_URL_TTL_MINUTES);
        PresignedUpload {
            upload_url: self.signed_url(UrlKind::Upload, blob_path, expires_at),
            blob_path: blob_path.to_string(),
            expires_at,
        }
    }

    pub fn create_read_url(&self, blob_path: &str) -> String {
        let expires_at = Utc::now() + Duration::minutes(READ_URL_TTL_MINUTES);
        self.signed_url(UrlKind::Read, blob_path, expires_at)
    }

    /// Size in bytes of a stored file, if it exists.
    pub async fn blob_size(&self, blob_path: &str) -> Result<Option<i64>, BlobStoreError> {
        let size: Option<i64> = sqlx::query_scalar(
            "SELECT octet_length(data)::bigint FROM blob_data WHERE blob_path = $1",
        )
        .bind(blob_path)
        .fetch_optional(&self.pool)
        .await?;
        Ok(size)
    }

    pub async fn download_blob(&self, blob_path: &str) -> Result<Vec<u8>, BlobStoreError> {
        let data: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT data FROM blob_data WHERE blob_path = $1")
                .bind(blob_path)
                .fetch_optional(&self.pool)
                .await?;
        data.ok_or_else(|| BlobStoreError::NotFound(blob_path.to_string()))
    }

    async fn download_with_type(
        &self,
        blob_path: &str,
    ) -> Result<Option<(Vec<u8>, Option<String>)>, BlobStoreError> {
        let row: Option<(Vec<u8>, Option<String>)> =
            sqlx::query_as("SELECT data, content_type FROM blob_data WHERE blob_path = $1")
                .bind(blob_path)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row)
    }

    pub async fn upload_blob(
        &self,
        blob_path: &str,
        data: Vec<u8>,
        content_type: String,
    ) -> Result<(), BlobStoreError> {
        sqlx::query(
            "INSERT INTO blob_data (blob_path, content_type, data)
             VALUES ($1, $2, $3)
             ON CONFLICT (blob_path)
             DO UPDATE SET content_type = EXCLUDED.content_type, data = EXCLUDED.data",
        )
        .bind(blob_path)
        .bind(content_type)
        .bind(data)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_blob(&self, blob_path: &str) -> Result<(), BlobStoreError> {
        sqlx::query("DELETE FROM blob_data WHERE blob_path = $1")
            .bind(blob_path)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct SignedQuery {
    path: String,
    exp: i64,
    sig: String,
}

/// Public routes for signed blob URLs. The signature is the credential.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route(
            "/blobs/upload",
            put(upload_handler).layer(DefaultBodyLimit::max(MAX_BLOB_SIZE as usize)),
        )
        .route("/blobs/read", get(read_handler))
}

async fn upload_handler(
    State(state): State<AppState>,
    Query(query): Query<SignedQuery>,
    headers: axum::http::HeaderMap,
    body: Bytes,
) -> Response {
    let store = state.blob_store();
    if !store.verify(UrlKind::Upload, &query) {
        return (StatusCode::FORBIDDEN, "Invalid or expired upload URL").into_response();
    }
    if body.len() as i64 > MAX_BLOB_SIZE {
        return (StatusCode::PAYLOAD_TOO_LARGE, "File too large").into_response();
    }

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .unwrap_or("application/octet-stream")
        .to_string();

    match store
        .upload_blob(&query.path, body.to_vec(), content_type)
        .await
    {
        Ok(()) => StatusCode::CREATED.into_response(),
        Err(error) => {
            tracing::error!(%error, "failed to store uploaded blob");
            (StatusCode::INTERNAL_SERVER_ERROR, "Storage error").into_response()
        }
    }
}

async fn read_handler(State(state): State<AppState>, Query(query): Query<SignedQuery>) -> Response {
    let store = state.blob_store();
    if !store.verify(UrlKind::Read, &query) {
        return (StatusCode::FORBIDDEN, "Invalid or expired URL").into_response();
    }

    let (data, content_type) = match store.download_with_type(&query.path).await {
        Ok(Some(row)) => row,
        Ok(None) => return (StatusCode::NOT_FOUND, "Not found").into_response(),
        Err(error) => {
            tracing::error!(%error, "failed to read blob");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Storage error").into_response();
        }
    };

    let content_type = content_type.unwrap_or_else(|| "application/octet-stream".to_string());
    // Only raster images render inline; everything else downloads, so an
    // uploaded HTML or SVG file can never run script on this origin.
    let inline = matches!(
        content_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    );

    let mut response = data.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=300"),
    );
    if !inline {
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> BlobStore {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/unused")
            .unwrap();
        BlobStore::new(
            pool,
            &SecretString::new("test-secret".into()),
            "https://example.com/",
        )
    }

    fn query_of(url: &str) -> SignedQuery {
        let url = url::Url::parse(url).unwrap();
        let get = |k: &str| {
            url.query_pairs()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.into_owned())
                .unwrap()
        };
        SignedQuery {
            path: get("path"),
            exp: get("exp").parse().unwrap(),
            sig: get("sig"),
        }
    }

    #[tokio::test]
    async fn signed_urls_verify_only_for_their_kind_and_path() {
        let store = store();
        let upload = store.create_upload_url("attachments/p/a.png");
        assert!(
            upload
                .upload_url
                .starts_with("https://example.com/v1/blobs/upload?")
        );

        let q = query_of(&upload.upload_url);
        assert!(store.verify(UrlKind::Upload, &q));
        assert!(!store.verify(UrlKind::Read, &q));

        let tampered = SignedQuery {
            path: "attachments/p/other.png".to_string(),
            ..q
        };
        assert!(!store.verify(UrlKind::Upload, &tampered));
    }

    #[tokio::test]
    async fn expired_urls_are_rejected() {
        let store = store();
        let exp = Utc::now().timestamp() - 1;
        let q = SignedQuery {
            path: "x".to_string(),
            exp,
            sig: store.sign(UrlKind::Read, "x", exp),
        };
        assert!(!store.verify(UrlKind::Read, &q));
    }
}
