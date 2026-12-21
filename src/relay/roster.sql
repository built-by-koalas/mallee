-- The relay indexes the signed history to check sessions and organization access in the same transaction.
CREATE TABLE roster_events (
    account TEXT NOT NULL REFERENCES accounts, seq INTEGER NOT NULL,
    digest TEXT NOT NULL, entry TEXT NOT NULL, reset INTEGER NOT NULL,
    PRIMARY KEY(account, seq)
);
CREATE TABLE device_keys (
    account TEXT NOT NULL REFERENCES accounts, signing TEXT NOT NULL,
    wrapping TEXT UNIQUE NOT NULL, expires INTEGER NOT NULL, retired INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(account, signing), UNIQUE(signing)
);
CREATE TABLE device_requests (
    account TEXT NOT NULL REFERENCES accounts, fingerprint TEXT NOT NULL, claim TEXT NOT NULL, until INTEGER NOT NULL,
    PRIMARY KEY(account, fingerprint)
);
CREATE VIEW disabled AS SELECT * FROM device_keys WHERE retired OR expires<=unixepoch();
CREATE VIEW trusted AS SELECT * FROM device_keys WHERE retired=0 AND expires>unixepoch();
DROP VIEW eligible;
CREATE VIEW eligible AS
    SELECT s.digest, s.account, m.role, m.org
    FROM sessions s JOIN members m ON m.account=s.account
    JOIN devices d ON d.org=m.org AND d.account=m.account AND d.device=s.device
    JOIN trusted k ON k.account=s.account AND k.signing=s.device
    WHERE d.approved=1 AND s.expires>unixepoch()
    AND NOT EXISTS(SELECT 1 FROM revoked r WHERE r.org=m.org AND r.digest=s.digest);
-- Emergency owner access restores administration only. It must never transfer a thread grant.
-- Keep this requirement across unapproval. A spare cannot clear it by toggling approval.
CREATE TABLE recovery_owners (
    org TEXT NOT NULL, account TEXT NOT NULL, device TEXT NOT NULL,
    PRIMARY KEY(org,account,device),
    FOREIGN KEY(org,account,device) REFERENCES devices ON DELETE CASCADE
);
CREATE VIEW full_eligible AS
    SELECT e.*,s.device FROM eligible e JOIN sessions s USING(digest)
    WHERE NOT EXISTS(SELECT 1 FROM recovery_owners r
                     WHERE r.org=e.org AND r.account=e.account AND r.device=s.device);
