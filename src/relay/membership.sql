-- Signed per-thread membership epochs, active verified device set, and single-use invitations.
ALTER TABLE threads ADD COLUMN frozen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE threads ADD COLUMN creator TEXT;
UPDATE threads SET creator = (
    SELECT a.actor FROM audit a
    WHERE a.org = threads.org
      AND json_extract(a.entry, '$.action') = 'thread_create'
      AND json_extract(a.entry, '$.thread') = threads.name
    ORDER BY a.seq ASC LIMIT 1
) WHERE creator IS NULL;
CREATE TABLE thread_membership_events (
    org TEXT NOT NULL, thread TEXT NOT NULL, epoch INTEGER NOT NULL CHECK(epoch>0),
    digest TEXT NOT NULL CHECK(length(digest)=64), entry TEXT NOT NULL,
    PRIMARY KEY(org, thread, epoch),
    FOREIGN KEY(org, thread) REFERENCES threads ON DELETE CASCADE
);
CREATE TABLE thread_members (
    org TEXT NOT NULL, thread TEXT NOT NULL, account TEXT NOT NULL, device TEXT NOT NULL,
    PRIMARY KEY(org, thread, account, device),
    FOREIGN KEY(org, thread) REFERENCES threads ON DELETE CASCADE,
    FOREIGN KEY(account, device) REFERENCES device_keys(account, signing)
);
CREATE TABLE thread_invites (
    org TEXT NOT NULL, thread TEXT NOT NULL,
    target_account TEXT NOT NULL, target_device TEXT NOT NULL,
    issuer_account TEXT NOT NULL, issuer_device TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    invite TEXT NOT NULL, acceptance TEXT, until INTEGER NOT NULL,
    PRIMARY KEY(org, thread, target_account, target_device),
    FOREIGN KEY(org, thread) REFERENCES threads ON DELETE CASCADE
);
CREATE VIEW eligible_thread_devices AS
    SELECT a.org, a.thread, a.account, d.device, k.wrapping
    FROM audience a
    JOIN devices d ON d.org=a.org AND d.account=a.account AND d.approved=1
    JOIN trusted k ON k.account=a.account AND k.signing=d.device
    WHERE NOT EXISTS(SELECT 1 FROM recovery_owners r
                     WHERE r.org=a.org AND r.account=a.account AND r.device=d.device);
