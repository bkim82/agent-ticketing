-- Attachment file contents, stored in Postgres instead of object storage.
-- Keyed by the blob path recorded in blobs.blob_path / thumbnail_blob_path.
CREATE TABLE IF NOT EXISTS blob_data (
    blob_path    TEXT PRIMARY KEY,
    content_type TEXT,
    data         BYTEA NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
