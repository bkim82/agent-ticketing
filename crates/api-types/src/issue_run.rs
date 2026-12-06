//! Shared status of agent runs on a ticket.
//!
//! The run itself (worktree, logs, diffs) stays on the machine of the person
//! who started it. Only this summary is stored on the hosted server.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Type;
use ts_rs::TS;
use uuid::Uuid;

/// Longest result summary kept, in characters.
pub const MAX_RUN_RESULT_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, TS)]
#[sqlx(type_name = "run_action", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum RunAction {
    Implement,
    SecurityCheck,
    CodeReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, TS)]
#[sqlx(type_name = "run_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, sqlx::FromRow)]
pub struct IssueRun {
    pub id: Uuid,
    pub project_id: Uuid,
    pub issue_id: Uuid,
    /// The hosted workspace record of the local run, once one exists.
    pub workspace_id: Option<Uuid>,
    /// Who asked for the run. The run happens on this person's machine.
    pub requested_by_user_id: Uuid,
    pub action: RunAction,
    pub status: RunStatus,
    /// Order within the ticket's queue.
    pub position: i32,
    pub result_summary: Option<String>,
    pub pr_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    /// Last heartbeat from the requester's app. Stale means "owner offline".
    pub owner_last_seen_at: Option<DateTime<Utc>>,
}

/// Sent by the owner's app when an agent starts in a workspace.
#[derive(Debug, Serialize, Deserialize)]
pub struct StartRunRequest {
    pub local_workspace_id: Uuid,
}

/// Sent by the owner's app when an agent stops in a workspace.
#[derive(Debug, Serialize, Deserialize)]
pub struct FinishRunRequest {
    pub local_workspace_id: Uuid,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_summary: Option<String>,
}

/// Adds an action to the end of a ticket's queue. It runs on the requester's
/// machine when its turn comes.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct QueueRunRequest {
    pub action: RunAction,
}

/// A queued run of the caller's whose turn has come, with what their app
/// needs to start it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NextRun {
    pub run: IssueRun,
    pub issue_title: String,
    pub issue_description: Option<String>,
    /// The caller's local workspace to run it in: the one the run is bound
    /// to, else the caller's latest workspace on the ticket.
    pub local_workspace_id: Option<Uuid>,
}

/// Marks a queued run as failed before it could start.
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct FailQueuedRunRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_summary: Option<String>,
}
