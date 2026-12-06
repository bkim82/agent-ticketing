//! Shared run status rows and the owner heartbeat.

use api_types::{IssueRun, MAX_RUN_RESULT_CHARS, NextRun, RunAction, RunStatus};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

const SELECT_RUN: &str = r#"
    SELECT r.id, r.project_id, r.issue_id, r.workspace_id, r.requested_by_user_id,
           r.action, r.status, r.position, r.result_summary, r.pr_url,
           r.created_at, r.started_at, r.finished_at, r.updated_at,
           p.last_seen_at AS owner_last_seen_at
    FROM issue_runs r
    LEFT JOIN user_presence p ON p.user_id = r.requested_by_user_id
"#;

/// True when no earlier run on the same ticket is still queued or running.
const IS_HEAD_OF_QUEUE: &str = r#"
    NOT EXISTS (SELECT 1 FROM issue_runs ahead
                WHERE ahead.issue_id = r.issue_id
                  AND ahead.position < r.position
                  AND ahead.status IN ('queued', 'running'))
"#;

pub struct IssueRunRepository;

/// Workspace fields needed to attach a run to it.
struct WorkspaceLink {
    id: Uuid,
    project_id: Uuid,
    issue_id: Option<Uuid>,
    owner_user_id: Uuid,
}

#[derive(Debug, thiserror::Error)]
pub enum IssueRunError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("workspace not found")]
    WorkspaceNotFound,
    #[error("only the workspace owner can report its runs")]
    NotOwner,
    #[error("run not found")]
    RunNotFound,
    #[error("only the person who queued the run can change it")]
    NotRequester,
    #[error("the run has already started")]
    NotQueued,
}

fn truncate_summary(summary: Option<String>) -> Option<String> {
    summary
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.chars().count() <= MAX_RUN_RESULT_CHARS {
                s
            } else {
                let mut cut: String = s.chars().take(MAX_RUN_RESULT_CHARS - 1).collect();
                cut.push('…');
                cut
            }
        })
}

impl IssueRunRepository {
    pub async fn list_by_project(
        pool: &PgPool,
        project_id: Uuid,
    ) -> Result<Vec<IssueRun>, sqlx::Error> {
        sqlx::query_as::<_, IssueRun>(&format!(
            "{SELECT_RUN} WHERE r.project_id = $1 ORDER BY r.issue_id, r.position"
        ))
        .bind(project_id)
        .fetch_all(pool)
        .await
    }

    async fn find_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
    ) -> Result<IssueRun, sqlx::Error> {
        sqlx::query_as::<_, IssueRun>(&format!("{SELECT_RUN} WHERE r.id = $1"))
            .bind(id)
            .fetch_one(&mut **tx)
            .await
    }

    async fn workspace_link(
        tx: &mut Transaction<'_, Postgres>,
        local_workspace_id: Uuid,
        user_id: Uuid,
    ) -> Result<WorkspaceLink, IssueRunError> {
        let row: Option<(Uuid, Uuid, Option<Uuid>, Uuid)> = sqlx::query_as(
            "SELECT id, project_id, issue_id, owner_user_id FROM workspaces
             WHERE local_workspace_id = $1 FOR UPDATE",
        )
        .bind(local_workspace_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (id, project_id, issue_id, owner_user_id) =
            row.ok_or(IssueRunError::WorkspaceNotFound)?;
        if owner_user_id != user_id {
            return Err(IssueRunError::NotOwner);
        }
        Ok(WorkspaceLink {
            id,
            project_id,
            issue_id,
            owner_user_id,
        })
    }

    /// Marks the workspace's run as running. Reuses the workspace's latest run
    /// (a follow-up continues the same run), or adds an Implement run.
    /// Returns `None` when the workspace is not linked to a ticket.
    pub async fn start_for_workspace(
        pool: &PgPool,
        user_id: Uuid,
        local_workspace_id: Uuid,
    ) -> Result<Option<IssueRun>, IssueRunError> {
        let mut tx = pool.begin().await?;
        let ws = Self::workspace_link(&mut tx, local_workspace_id, user_id).await?;
        let Some(issue_id) = ws.issue_id else {
            return Ok(None);
        };

        // A queued run of this person's whose turn has come starts here.
        let queued: Option<Uuid> = sqlx::query_scalar(&format!(
            "SELECT r.id FROM issue_runs r
             WHERE r.issue_id = $1 AND r.requested_by_user_id = $2 AND r.status = 'queued'
               AND (r.workspace_id IS NULL OR r.workspace_id = $3)
               AND {IS_HEAD_OF_QUEUE}
             ORDER BY r.position LIMIT 1"
        ))
        .bind(issue_id)
        .bind(user_id)
        .bind(ws.id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(id) = queued {
            sqlx::query(
                "UPDATE issue_runs SET status = 'running', workspace_id = $2,
                     started_at = NOW(), updated_at = NOW()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(ws.id)
            .execute(&mut *tx)
            .await?;
            let run = Self::find_in_tx(&mut tx, id).await?;
            tx.commit().await?;
            return Ok(Some(run));
        }

        let latest: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM issue_runs WHERE workspace_id = $1
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(ws.id)
        .fetch_optional(&mut *tx)
        .await?;

        let run_id = match latest {
            Some(id) => {
                sqlx::query(
                    "UPDATE issue_runs SET status = 'running', started_at = NOW(),
                         finished_at = NULL, result_summary = NULL, updated_at = NOW()
                     WHERE id = $1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                id
            }
            None => {
                sqlx::query_scalar(
                    "INSERT INTO issue_runs (project_id, issue_id, workspace_id,
                         requested_by_user_id, action, status, position, started_at)
                     VALUES ($1, $2, $3, $4, $5, 'running',
                         (SELECT COALESCE(MAX(position) + 1, 0) FROM issue_runs WHERE issue_id = $2),
                         NOW())
                     RETURNING id",
                )
                .bind(ws.project_id)
                .bind(issue_id)
                .bind(ws.id)
                .bind(ws.owner_user_id)
                .bind(RunAction::Implement)
                .fetch_one(&mut *tx)
                .await?
            }
        };

        let run = Self::find_in_tx(&mut tx, run_id).await?;
        tx.commit().await?;
        Ok(Some(run))
    }

    /// Records the end of the workspace's running run. Returns `None` when
    /// nothing was running there.
    pub async fn finish_for_workspace(
        pool: &PgPool,
        user_id: Uuid,
        local_workspace_id: Uuid,
        status: RunStatus,
        result_summary: Option<String>,
    ) -> Result<Option<IssueRun>, IssueRunError> {
        let mut tx = pool.begin().await?;
        let ws = Self::workspace_link(&mut tx, local_workspace_id, user_id).await?;

        let run_id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE issue_runs SET status = $2, finished_at = NOW(),
                 result_summary = $3, updated_at = NOW()
             WHERE id = (SELECT id FROM issue_runs
                         WHERE workspace_id = $1 AND status = 'running'
                         ORDER BY created_at DESC LIMIT 1)
             RETURNING id",
        )
        .bind(ws.id)
        .bind(status)
        .bind(truncate_summary(result_summary))
        .fetch_optional(&mut *tx)
        .await?;

        let run = match run_id {
            Some(id) => Some(Self::find_in_tx(&mut tx, id).await?),
            None => None,
        };
        tx.commit().await?;
        Ok(run)
    }

    /// Puts the PR link on the workspace's latest run.
    pub async fn set_pr_url_for_workspace<'e, E>(
        executor: E,
        workspace_id: Uuid,
        pr_url: &str,
    ) -> Result<(), sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
    {
        sqlx::query(
            "UPDATE issue_runs SET pr_url = $2, updated_at = NOW()
             WHERE id = (SELECT id FROM issue_runs WHERE workspace_id = $1
                         ORDER BY created_at DESC LIMIT 1)",
        )
        .bind(workspace_id)
        .bind(pr_url)
        .execute(executor)
        .await?;
        Ok(())
    }

    /// Adds an action to the end of the ticket's queue, to run on the
    /// requester's machine.
    pub async fn enqueue(
        pool: &PgPool,
        user_id: Uuid,
        project_id: Uuid,
        issue_id: Uuid,
        action: RunAction,
    ) -> Result<IssueRun, sqlx::Error> {
        let mut tx = pool.begin().await?;
        // Serialize position numbering per ticket.
        sqlx::query("SELECT id FROM issues WHERE id = $1 FOR UPDATE")
            .bind(issue_id)
            .execute(&mut *tx)
            .await?;
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO issue_runs (project_id, issue_id, requested_by_user_id, action, position)
             VALUES ($1, $2, $3, $4,
                 (SELECT COALESCE(MAX(position) + 1, 0) FROM issue_runs WHERE issue_id = $2))
             RETURNING id",
        )
        .bind(project_id)
        .bind(issue_id)
        .bind(user_id)
        .bind(action)
        .fetch_one(&mut *tx)
        .await?;
        let run = Self::find_in_tx(&mut tx, id).await?;
        tx.commit().await?;
        Ok(run)
    }

    /// Locks a queued run that belongs to `user_id`, for removal or failure.
    async fn own_queued_run(
        tx: &mut Transaction<'_, Postgres>,
        user_id: Uuid,
        run_id: Uuid,
    ) -> Result<(), IssueRunError> {
        let row: Option<(Uuid, RunStatus)> = sqlx::query_as(
            "SELECT requested_by_user_id, status FROM issue_runs WHERE id = $1 FOR UPDATE",
        )
        .bind(run_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (requester, status) = row.ok_or(IssueRunError::RunNotFound)?;
        if requester != user_id {
            return Err(IssueRunError::NotRequester);
        }
        if status != RunStatus::Queued {
            return Err(IssueRunError::NotQueued);
        }
        Ok(())
    }

    /// Takes a queued run out of the queue. Only its requester can.
    pub async fn remove_queued(
        pool: &PgPool,
        user_id: Uuid,
        run_id: Uuid,
    ) -> Result<(), IssueRunError> {
        let mut tx = pool.begin().await?;
        Self::own_queued_run(&mut tx, user_id, run_id).await?;
        sqlx::query("DELETE FROM issue_runs WHERE id = $1")
            .bind(run_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Marks a queued run as failed when the requester's app can't start it.
    pub async fn fail_queued(
        pool: &PgPool,
        user_id: Uuid,
        run_id: Uuid,
        result_summary: Option<String>,
    ) -> Result<IssueRun, IssueRunError> {
        let mut tx = pool.begin().await?;
        Self::own_queued_run(&mut tx, user_id, run_id).await?;
        sqlx::query(
            "UPDATE issue_runs SET status = 'failed', finished_at = NOW(),
                 result_summary = $2, updated_at = NOW()
             WHERE id = $1",
        )
        .bind(run_id)
        .bind(truncate_summary(result_summary))
        .execute(&mut *tx)
        .await?;
        let run = Self::find_in_tx(&mut tx, run_id).await?;
        tx.commit().await?;
        Ok(run)
    }

    /// The caller's queued runs whose turn has come, at most one per ticket.
    pub async fn next_for_user(pool: &PgPool, user_id: Uuid) -> Result<Vec<NextRun>, sqlx::Error> {
        let runs = sqlx::query_as::<_, IssueRun>(&format!(
            "{SELECT_RUN} WHERE r.requested_by_user_id = $1 AND r.status = 'queued'
                AND {IS_HEAD_OF_QUEUE}
             ORDER BY r.created_at"
        ))
        .bind(user_id)
        .fetch_all(pool)
        .await?;

        let mut next = Vec::with_capacity(runs.len());
        for run in runs {
            let (issue_title, issue_description): (String, Option<String>) =
                sqlx::query_as("SELECT title, description FROM issues WHERE id = $1")
                    .bind(run.issue_id)
                    .fetch_one(pool)
                    .await?;
            let local_workspace_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT local_workspace_id FROM workspaces
                 WHERE owner_user_id = $1 AND local_workspace_id IS NOT NULL
                   AND (id = $2 OR ($2 IS NULL AND issue_id = $3 AND NOT archived))
                 ORDER BY updated_at DESC LIMIT 1",
            )
            .bind(user_id)
            .bind(run.workspace_id)
            .bind(run.issue_id)
            .fetch_optional(pool)
            .await?
            .flatten();
            next.push(NextRun {
                run,
                issue_title,
                issue_description,
                local_workspace_id,
            });
        }
        Ok(next)
    }

    pub async fn heartbeat(pool: &PgPool, user_id: Uuid) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO user_presence (user_id, last_seen_at) VALUES ($1, NOW())
             ON CONFLICT (user_id) DO UPDATE SET last_seen_at = NOW()",
        )
        .bind(user_id)
        .execute(pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_are_trimmed_and_capped() {
        assert_eq!(truncate_summary(Some("  ".into())), None);
        assert_eq!(truncate_summary(Some(" ok ".into())).as_deref(), Some("ok"));
        let long = "é".repeat(MAX_RUN_RESULT_CHARS + 10);
        let cut = truncate_summary(Some(long)).unwrap();
        assert_eq!(cut.chars().count(), MAX_RUN_RESULT_CHARS);
        assert!(cut.ends_with('…'));
    }
}
