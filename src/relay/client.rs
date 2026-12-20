//! The local cursor is the last committed row. A receipt alone cannot advance it.
use super::{
    Hello, MAX_BODY, Reply, Request, VERSION, checkpoint, decode, frame, head, line, open, record, send, valid,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::io::{BufRead, Read, Write};

const OUTBOX: &str = "CREATE TABLE outbox(
    ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(log, id)
);
CREATE INDEX outbox_fifo ON outbox(log, ticket);";

fn client(log: &str) -> Result<Connection, String> {
    let db = open(&crate::data_dir(), "client.db", OUTBOX)?;
    // Positive unique sequences make count == max equivalent to a complete prefix.
    let gap: bool = db
        .query_row("SELECT count(*) <> coalesce(max(seq), 0) FROM events WHERE log=?1", [log], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if gap {
        return Err(format!("gap in local relay log {log}. Preserve the database and restore a complete copy"));
    }
    Ok(db)
}

pub(super) fn read(log: &str, out: &mut impl Write) -> Result<(), String> {
    let root = crate::data_dir();
    match super::directory(&root, false).and_then(|_| root.join("relay/client.db").symlink_metadata()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return send(out, &Reply::End { log: log.into(), seq: 0 });
        }
        Err(e) => return Err(e.to_string()),
        Ok(metadata) if !metadata.is_file() => return Err("expected a regular relay client database".into()),
        Ok(_) => {}
    }
    super::replay(&client(log)?, log.into(), 0, None, out)
}

fn conflict(log: &str, id: &str) -> String {
    format!("relay log {log:?}, event {id:?} has different bytes. Any pending draft was retained")
}

fn known(db: &Connection, log: &str, id: &str, body: &[u8]) -> Result<bool, String> {
    let same: Option<bool> = db
        .query_row(
            "SELECT min(same) FROM (
                SELECT body = ?3 AS same FROM outbox WHERE log = ?1 AND id = ?2
                UNION ALL SELECT body = ?3 FROM events WHERE log = ?1 AND id = ?2
            )",
            params![log, id, body],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    match same {
        Some(false) => Err(conflict(log, id)),
        _ => Ok(same.is_some()),
    }
}

pub(super) fn queue(log: &str, id: &str, input: impl Read) -> Result<(), String> {
    let mut body = Vec::new();
    input.take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
    if body.len() > MAX_BODY {
        return Err("relay body exceeds 64 KiB".into());
    }
    let mut db = client(log)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    if !known(&tx, log, id, &body)? {
        tx.execute("INSERT INTO outbox(log, id, body) VALUES (?1, ?2, ?3)", params![log, id, body])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead) -> Result<T, String> {
    let bytes = line(input)?.ok_or("relay disconnected")?;
    frame(&bytes).ok_or_else(|| "invalid relay response".into())
}

struct Event {
    seq: i64,
    id: String,
    body: Vec<u8>,
}

fn remember(db: &mut Connection, log: &str, events: &[Event]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    for Event { id, seq, body } in events {
        if record(&tx, log, id, body).map_err(|e| e.to_string())? != Some(*seq) {
            return Err("inconsistent relay sequence".into());
        }
        // Another writer can claim a pending ID. Keep its log entry and preserve our different draft.
        tx.execute("DELETE FROM outbox WHERE log = ?1 AND id = ?2 AND body = ?3", params![log, id, body])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn catch_up(
    db: &mut Connection,
    log: &str,
    mut after: i64,
    receipt: Option<Event>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i64, String> {
    let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
    send(out, &Request::Read { log: log.into(), after, checkpoint })?;
    // Bound the buffer to 4 MiB of bodies. Never wait on a remote peer with a SQLite lock.
    let mut batch = Vec::new();
    loop {
        let incoming = line(input);
        let Ok(Some(bytes)) = incoming else {
            // A torn final frame must not erase the complete prefix received before it.
            remember(db, log, &batch)?;
            return Err(incoming.err().unwrap_or_else(|| "relay disconnected".into()));
        };
        let reply = frame(&bytes).ok_or("invalid relay response")?;
        let Reply::Event { log: name, id, seq, body } = reply else {
            return match reply {
                Reply::End { log: name, seq }
                    if name == log && seq == after && receipt.is_none_or(|e| e.seq <= seq) =>
                {
                    remember(db, log, &batch)?;
                    Ok(seq)
                }
                Reply::Ahead => Err("relay is behind the local copy".into()),
                Reply::Diverged => Err("relay history differs from the local copy".into()),
                _ => Err("unexpected event or gap in relay replay".into()),
            };
        };
        if name != log || !valid(&id) || after.checked_add(1) != Some(seq) {
            return Err("unexpected event or gap in relay replay".into());
        }
        let body = decode(&body).ok_or("invalid relay body")?;
        if let Some(sent) = &receipt
            && ((seq == sent.seq) != (id == sent.id) || seq == sent.seq && body != sent.body)
        {
            return Err("receipt does not match relay replay".into());
        }
        batch.push(Event { seq, id, body });
        after = seq;
        if batch.len() == 64 {
            remember(db, log, &batch)?;
            batch.clear();
        }
    }
}

struct Draft {
    id: String,
    body: Vec<u8>,
    current: i64,
    conflict: bool,
}

pub(super) fn sync(log: &str, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
    let Hello { relay } = receive(input)?;
    if relay != VERSION {
        return Err(format!("unsupported relay version {relay}"));
    }
    let mut db = client(log)?;
    // Learn what committed before a lost receipt, then send the oldest remaining item.
    let mut after = head(&db, log).map_err(|e| e.to_string())?;
    after = catch_up(&mut db, log, after, None, input, out)?;
    loop {
        // The prefix and the next draft must come from one SQLite snapshot.
        let next = db
            .query_row(
                "SELECT id, body, (SELECT coalesce(max(seq),0) FROM events WHERE log=?1),
                    EXISTS(SELECT 1 FROM events WHERE log=?1 AND id=o.id)
                 FROM outbox o WHERE log = ?1 ORDER BY ticket LIMIT 1",
                [log],
                |r| Ok(Draft { id: r.get(0)?, body: r.get(1)?, current: r.get(2)?, conflict: r.get(3)? }),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(Draft { id, body, current, conflict: blocked }) = next else { return Ok(()) };
        if current < after {
            return Err("local relay history changed during sync".into());
        }
        if current > after {
            after = catch_up(&mut db, log, current, None, input, out)?;
            continue;
        }
        if blocked {
            return Err(conflict(log, &id));
        }
        send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(&body) })?;
        let seq = match receive(input)? {
            Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
            Reply::Conflict => {
                catch_up(&mut db, log, after, None, input, out)?;
                return Err(conflict(log, &id));
            }
            _ => return Err("unexpected relay receipt".into()),
        };
        // Other clients may have appended between our read and our write.
        after = catch_up(&mut db, log, after, Some(Event { seq, id, body }), input, out)?;
    }
}
