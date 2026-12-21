-- Slugs are immutable and never reused. Every cross-table grant carries its organization.
CREATE TABLE organizations(name TEXT PRIMARY KEY NOT NULL);
CREATE TABLE invitations(
    org TEXT NOT NULL REFERENCES organizations, account TEXT NOT NULL REFERENCES accounts,
    PRIMARY KEY(org, account)
);
CREATE TABLE members(
    org TEXT NOT NULL REFERENCES organizations, account TEXT NOT NULL REFERENCES accounts,
    role TEXT NOT NULL CHECK(role IN ('owner','admin','member')),
    PRIMARY KEY(org, account)
);
CREATE TABLE devices(
    org TEXT NOT NULL, account TEXT NOT NULL, device TEXT NOT NULL, approved INTEGER NOT NULL CHECK(approved IN(0,1)),
    PRIMARY KEY(org, account, device),
    FOREIGN KEY(org, account) REFERENCES members ON DELETE CASCADE
);
-- A proof can arrive after a revoke. Compare the login's starting point, even for sessions not yet inserted.
ALTER TABLE sessions ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
CREATE TABLE revocations(
    generation INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
    org TEXT NOT NULL REFERENCES organizations, account TEXT NOT NULL REFERENCES accounts,
    UNIQUE(org, account)
);
CREATE VIEW revoked AS
    SELECT r.org,s.digest FROM revocations r JOIN sessions s ON s.account=r.account
    WHERE s.generation<r.generation;
CREATE TABLE groups(
    org TEXT NOT NULL REFERENCES organizations, name TEXT NOT NULL,
    PRIMARY KEY(org, name)
);
CREATE TABLE group_members(
    org TEXT NOT NULL, team TEXT NOT NULL, account TEXT NOT NULL,
    PRIMARY KEY(org, team, account),
    FOREIGN KEY(org, team) REFERENCES groups,
    FOREIGN KEY(org, account) REFERENCES members ON DELETE CASCADE
);
CREATE TABLE threads(
    org TEXT NOT NULL REFERENCES organizations, name TEXT NOT NULL,
    PRIMARY KEY(org, name)
);
CREATE TABLE account_grants(
    org TEXT NOT NULL, thread TEXT NOT NULL, account TEXT NOT NULL,
    PRIMARY KEY(org, thread, account),
    FOREIGN KEY(org, thread) REFERENCES threads,
    FOREIGN KEY(org, account) REFERENCES members ON DELETE CASCADE
);
CREATE TABLE group_grants(
    org TEXT NOT NULL, thread TEXT NOT NULL, team TEXT NOT NULL,
    PRIMARY KEY(org, thread, team),
    FOREIGN KEY(org, thread) REFERENCES threads,
    FOREIGN KEY(org, team) REFERENCES groups
);
CREATE TABLE audit(
    org TEXT NOT NULL REFERENCES organizations, seq INTEGER NOT NULL,
    actor TEXT NOT NULL REFERENCES accounts, device TEXT NOT NULL, at INTEGER NOT NULL, entry TEXT NOT NULL,
    PRIMARY KEY(org, seq)
);
CREATE INDEX memberships_by_account ON members(account, org);
CREATE INDEX invitations_by_account ON invitations(account, org);
CREATE INDEX groups_by_account ON group_members(org, account, team);
CREATE INDEX grants_by_account ON account_grants(org, account, thread);
CREATE INDEX sessions_by_account ON sessions(account);
CREATE VIEW eligible AS
    SELECT s.digest, s.account, m.role, m.org
    FROM sessions s JOIN members m ON m.account=s.account
    JOIN devices d ON d.org=m.org AND d.account=m.account AND d.device=s.device
    WHERE d.approved=1 AND s.expires>unixepoch()
    AND NOT EXISTS(SELECT 1 FROM revoked r WHERE r.org=m.org AND r.digest=s.digest);
CREATE VIEW audience AS
    SELECT org,thread,account FROM account_grants
    UNION ALL
    SELECT g.org,g.thread,m.account FROM group_grants g
    JOIN group_members m ON m.org=g.org AND m.team=g.team;
