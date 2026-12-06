-- Shared status of agent runs. The runs themselves stay on the owner's machine.
CREATE TYPE run_action AS ENUM ('implement', 'security_check', 'code_review');
CREATE TYPE run_status AS ENUM ('queued', 'running', 'done', 'failed');

CREATE TABLE issue_runs (
    id                   UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id           UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    issue_id             UUID NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    workspace_id         UUID REFERENCES workspaces(id) ON DELETE SET NULL,
    requested_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    action               run_action NOT NULL,
    status               run_status NOT NULL DEFAULT 'queued',
    position             INTEGER NOT NULL DEFAULT 0,
    result_summary       TEXT CHECK (char_length(result_summary) <= 500),
    pr_url               TEXT,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    started_at           TIMESTAMPTZ,
    finished_at          TIMESTAMPTZ,
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_issue_runs_project_id ON issue_runs(project_id);
CREATE INDEX idx_issue_runs_issue_position ON issue_runs(issue_id, position);
CREATE INDEX idx_issue_runs_workspace_id ON issue_runs(workspace_id) WHERE workspace_id IS NOT NULL;

-- Heartbeat from each person's local app, for "owner offline".
CREATE TABLE user_presence (
    user_id      UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
