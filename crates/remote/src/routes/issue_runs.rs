//! Run status reported by the owner's app, and its heartbeat.

use api_types::{
    FailQueuedRunRequest, FinishRunRequest, IssueRun, NextRun, QueueRunRequest, RunStatus,
    StartRunRequest,
};
use axum::{
    Json, Router,
    extract::{Extension, Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use tracing::instrument;
use uuid::Uuid;

use super::{error::ErrorResponse, organization_members::ensure_issue_access};
use crate::{
    AppState,
    auth::RequestContext,
    db::{
        issue_runs::{IssueRunError, IssueRunRepository},
        issues::IssueRepository,
    },
};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/runs/start", post(start_run))
        .route("/runs/finish", post(finish_run))
        .route("/runs/next", get(next_runs))
        .route("/runs/{run_id}", delete(remove_queued_run))
        .route("/runs/{run_id}/fail", post(fail_queued_run))
        .route("/issues/{issue_id}/runs", post(queue_run))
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
        IssueRunError::RunNotFound => ErrorResponse::new(StatusCode::NOT_FOUND, "run not found"),
        IssueRunError::NotRequester => ErrorResponse::new(
            StatusCode::FORBIDDEN,
            "only the person who queued the run can change it",
        ),
        IssueRunError::NotQueued => {
            ErrorResponse::new(StatusCode::CONFLICT, "the run has already started")
        }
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

fn db_error(error: sqlx::Error) -> ErrorResponse {
    run_error(IssueRunError::Database(error))
}

#[instrument(name = "runs.queue", skip(state, ctx, payload), fields(user_id = %ctx.user.id))]
async fn queue_run(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
    Path(issue_id): Path<Uuid>,
    Json(payload): Json<QueueRunRequest>,
) -> Result<Json<IssueRun>, ErrorResponse> {
    ensure_issue_access(state.pool(), ctx.user.id, issue_id).await?;
    let issue = IssueRepository::find_by_id(state.pool(), issue_id)
        .await
        .map_err(|error| {
            tracing::error!(?error, %issue_id, "failed to load issue");
            ErrorResponse::new(StatusCode::INTERNAL_SERVER_ERROR, "failed to queue run")
        })?
        .ok_or_else(|| ErrorResponse::new(StatusCode::NOT_FOUND, "issue not found"))?;
    IssueRunRepository::enqueue(
        state.pool(),
        ctx.user.id,
        issue.project_id,
        issue_id,
        payload.action,
    )
    .await
    .map(Json)
    .map_err(db_error)
}

#[instrument(name = "runs.remove", skip(state, ctx), fields(user_id = %ctx.user.id))]
async fn remove_queued_run(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
    Path(run_id): Path<Uuid>,
) -> Result<StatusCode, ErrorResponse> {
    IssueRunRepository::remove_queued(state.pool(), ctx.user.id, run_id)
        .await
        .map_err(run_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[instrument(name = "runs.fail", skip(state, ctx, payload), fields(user_id = %ctx.user.id))]
async fn fail_queued_run(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
    Path(run_id): Path<Uuid>,
    Json(payload): Json<FailQueuedRunRequest>,
) -> Result<Json<IssueRun>, ErrorResponse> {
    IssueRunRepository::fail_queued(state.pool(), ctx.user.id, run_id, payload.result_summary)
        .await
        .map(Json)
        .map_err(run_error)
}

async fn next_runs(
    State(state): State<AppState>,
    Extension(ctx): Extension<RequestContext>,
) -> Result<Json<Vec<NextRun>>, ErrorResponse> {
    IssueRunRepository::next_for_user(state.pool(), ctx.user.id)
        .await
        .map(Json)
        .map_err(db_error)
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
