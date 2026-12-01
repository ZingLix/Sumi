-- Authentication secrets are deliberately excluded from personal ledger exports.
CREATE TABLE login_credentials (
    user_id uuid PRIMARY KEY REFERENCES users(id),
    username text NOT NULL UNIQUE,
    password_hash text NOT NULL,
    failed_attempts integer NOT NULL DEFAULT 0,
    locked_until timestamptz,
    changed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE login_sessions (
    token_hash text PRIMARY KEY CHECK(length(token_hash)=64),
    user_id uuid NOT NULL REFERENCES users(id),
    expires_at timestamptz NOT NULL,
    revoked boolean NOT NULL DEFAULT false
);
CREATE INDEX login_sessions_user ON login_sessions(user_id);
ALTER TABLE login_credentials ENABLE ROW LEVEL SECURITY;
ALTER TABLE login_credentials FORCE ROW LEVEL SECURITY;
CREATE POLICY login_identity ON login_credentials
    USING (username=current_setting('sumi.login',true) OR user_id=nullif(current_setting('sumi.user_id',true),'')::uuid)
    WITH CHECK (user_id=nullif(current_setting('sumi.user_id',true),'')::uuid);
ALTER TABLE login_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE login_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY session_identity ON login_sessions
    USING (token_hash=current_setting('sumi.session_hash',true) OR user_id=nullif(current_setting('sumi.user_id',true),'')::uuid)
    WITH CHECK (user_id=nullif(current_setting('sumi.user_id',true),'')::uuid);
