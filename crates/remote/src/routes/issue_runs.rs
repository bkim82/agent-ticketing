//! Run status reported by the owner's app, and its heartbeat.

use api_types::{FinishRunRequest, IssueRun, RunStatus, StartRunRequest};
use axum::{
    Json, Router,
    extract::{Extension, State},
    http::StatusCode,
    routing::post,
};
use tracing::instrument;

use super::error::ErrorResponse;
use crate::{
    AppState,
    auth::RequestContext,
    db::issue_runs::{IssueRunError, IssueRunRepository},
};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/runs/start", post(start_run))
        .route("/runs/finish", post(finish_run))
        .route("/presence/heartbeat", post(heartbeat))
}

fn run_error(error: IssueRunError) -> ErrorResponse {
    match error {
        IssueRunError::WorkspaceNotFound => {
            ErrorResponse::new(StatusCode::NOT_FOUND, "workspace not found")
        }
        IssueRunError::NotOwner => ErrorResponse::new(
            StatusCode::FORBIDDEN,
            "only the workspace owner can report its runs",
        ),
        IssueRunError::Database(error) => {
            tracing::error!(?error, "run status update failed");
            ErrorResponse::new(StatusCode::INTERNAL_SERVER_ERROR, "failed to update run")
        }
    }
}

#[instrument(name = "runs.start", skip(state, ctx, payload), fields(user_id = %ctx.user.id))]
async fn start_run(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
    Json(payload): Json<StartRunRequest>,
) -> Result<Json<Option<IssueRun>>, ErrorResponse> {
    IssueRunRepository::start_for_workspace(state.pool(), ctx.user.id, payload.local_workspace_id)
        .await
        .map(Json)
        .map_err(run_error)
}

#[instrument(name = "runs.finish", skip(state, ctx, payload), fields(user_id = %ctx.user.id))]
async fn finish_run(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
    Json(payload): Json<FinishRunRequest>,
) -> Result<Json<Option<IssueRun>>, ErrorResponse> {
    if !matches!(payload.status, RunStatus::Done | RunStatus::Failed) {
        return Err(ErrorResponse::new(
            StatusCode::BAD_REQUEST,
            "a finished run is done or failed",
        ));
    }
    IssueRunRepository::finish_for_workspace(
        state.pool(),
        ctx.user.id,
        payload.local_workspace_id,
        payload.status,
        payload.result_summary,
    )
    .await
    .map(Json)
    .map_err(run_error)
}

async fn heartbeat(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
) -> Result<StatusCode, ErrorResponse> {
    IssueRunRepository::heartbeat(state.pool(), ctx.user.id)
        .await
        .map_err(|error| {
            tracing::error!(?error, "heartbeat failed");
            ErrorResponse::new(StatusCode::INTERNAL_SERVER_ERROR, "heartbeat failed")
        })?;
    Ok(StatusCode::NO_CONTENT)
}
