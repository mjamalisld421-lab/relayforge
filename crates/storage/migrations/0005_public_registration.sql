ALTER TABLE users
    ADD COLUMN registration_source TEXT NOT NULL DEFAULT 'invite'
        CHECK (registration_source IN ('bootstrap', 'invite', 'public')),
    ADD COLUMN email_verified_at TIMESTAMPTZ,
    ADD COLUMN terms_accepted_at TIMESTAMPTZ;

UPDATE users SET registration_source = 'bootstrap' WHERE id = (
    SELECT u.id FROM users u
    JOIN workspace_memberships m ON m.user_id = u.id
    WHERE m.role = 'OWNER'
    ORDER BY u.created_at
    LIMIT 1
);

ALTER TABLE workspaces
    ADD COLUMN onboarding_step SMALLINT NOT NULL DEFAULT 7
        CHECK (onboarding_step BETWEEN 1 AND 7),
    ADD COLUMN outbound_webhooks_enabled BOOLEAN NOT NULL DEFAULT TRUE;

CREATE TABLE application_settings (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    registration_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    maximum_users INTEGER NOT NULL DEFAULT 100 CHECK (maximum_users BETWEEN 1 AND 10000),
    registrations_per_hour INTEGER NOT NULL DEFAULT 10 CHECK (registrations_per_hour BETWEEN 1 AND 1000),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT INTO application_settings (singleton) VALUES (TRUE);

CREATE INDEX users_created_at_idx ON users (created_at DESC);
