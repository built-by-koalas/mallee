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
    let path = crate::data_dir().join("relay/client.db");
    if path.is_absolute() && !path.try_exists().map_err(|e| e.to_string())? {
        return send(out, &Reply::End { log: log.into(), seq: 0 });
    }
    super::replay(&client(log)?, log.into(), 0, None, out)
}

fn known(db: &Connection, log: &str, id: &str, body: &[u8]) -> Result<bool, String> {
    let same: Option<bool> = db
        .query_row(
            "SELECT body = ?3 FROM outbox WHERE log = ?1 AND id = ?2
         UNION ALL SELECT body = ?3 FROM events WHERE log = ?1 AND id = ?2",
            params![log, id, body],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match same {
        Some(false) => Err("different bytes for the same relay event ID".into()),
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

fn remember(db: &mut Connection, log: &str, id: &str, seq: i64, body: &[u8]) -> Result<(), String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    known(&tx, log, id, body)?;
    if record(&tx, log, id, body).map_err(|e| e.to_string())? != Some(seq) {
        return Err("inconsistent relay sequence".into());
    }
    tx.execute("DELETE FROM outbox WHERE log = ?1 AND id = ?2", params![log, id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn catch_up(
    db: &mut Connection,
    log: &str,
    mut after: i64,
    receipt: Option<(i64, &str)>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i64, String> {
    let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
    send(out, &Request::Read { log: log.into(), after, checkpoint })?;
    loop {
        match receive(input)? {
            Reply::Event { log: name, id, seq, body } if name == log && valid(&id) && seq == after + 1 => {
                if let Some((at, expected)) = receipt
                    && (seq == at) != (id == expected)
                {
                    return Err("receipt does not match relay replay".into());
                }
                let body = decode(&body).ok_or("invalid relay body")?;
                remember(db, log, &id, seq, &body)?;
                after = seq;
            }
            Reply::End { log: name, seq } if name == log && seq == after && receipt.is_none_or(|(at, _)| at <= seq) => {
                return Ok(seq);
            }
            Reply::Ahead => return Err("relay is behind the local copy".into()),
            Reply::Diverged => return Err("relay history differs from the local copy".into()),
            _ => return Err("unexpected event or gap in relay replay".into()),
        }
    }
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
        let next: Option<(String, Vec<u8>, i64)> = db
            .query_row(
                "SELECT id, body, (SELECT coalesce(max(seq),0) FROM events WHERE log=?1)
                 FROM outbox WHERE log = ?1 ORDER BY ticket LIMIT 1",
                [log],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((id, body, current)) = next else { return Ok(()) };
        if current < after {
            return Err("local relay history changed during sync".into());
        }
        if current > after {
            after = catch_up(&mut db, log, current, None, input, out)?;
            continue;
        }
        send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(body) })?;
        let seq = match receive(input)? {
            Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
            Reply::Conflict => return Err("relay event ID already used for different bytes".into()),
            _ => return Err("unexpected relay receipt".into()),
        };
        // Other clients may have appended between our read and our write.
        after = catch_up(&mut db, log, after, Some((seq, &id)), input, out)?;
    }
}
