//! The web tab uses the same revision checks and stores as the local client.
use super::*;
use crate::api::{
    Backend, Command, Reply,
    documents::{Design, Note},
};

pub(super) const EDITOR: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; sandbox allow-scripts\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n";
pub(super) const POLICY: &str = "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; frame-ancestors 'self'; sandbox allow-same-origin\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n";

// An iframe can't send X-Mallee-Key. Give each authenticated preview one short-lived
// address for just that revision. Never put a session key in a URL or in the frame.
pub(super) struct Preview {
    until: Instant,
    checkout: String,
    slug: String,
    version: i64,
}

fn document(checkout: &str, command: Command) -> Result<Value, String> {
    let root = Backend::everywhere()?.checkout_dir(checkout)?;
    let Reply::Document(data) = Backend::open(&root)?.execute(command)? else {
        return Err("Expected a document.".into());
    };
    Ok(data)
}

impl Server {
    pub(super) fn frame_html(&self, ticket: &str) -> Result<String, String> {
        let preview = self
            .previews
            .lock()
            .unwrap()
            .remove(ticket)
            .filter(|p| p.until > Instant::now())
            .ok_or("Open this design again.")?;
        let action = Design::Version {
            slug: preview.slug,
            version: preview.version,
        };
        let mut data = document(&preview.checkout, Command::Design { action })?;
        serde_json::from_value(data["html"].take()).map_err(|e| e.to_string())
    }

    pub(super) fn document(&self, method: &str, params: &Value) -> Result<Value, String> {
        let checkout = params["checkout"].as_str().ok_or("Choose a checkout.")?;
        let action = params["action"].clone();
        if method == "note" {
            let action: Note = serde_json::from_value(action).map_err(|e| e.to_string())?;
            if !matches!(
                action,
                Note::Read { .. } | Note::Version { .. } | Note::Write { .. } | Note::Revert { .. }
            ) {
                return Err("Choose a note to open or edit.".into());
            }
            let mut reply = document(
                checkout,
                Command::Note {
                    mine: false,
                    action,
                },
            )?;
            if let Some(mut note) = reply.get_mut("note").map(Value::take) {
                note["history"] = reply["history"].take();
                return Ok(note);
            }
            return Ok(reply);
        }
        let action: Design = serde_json::from_value(action).map_err(|e| e.to_string())?;
        if !matches!(
            action,
            Design::Read { .. }
                | Design::Version { .. }
                | Design::Text { .. }
                | Design::Revert { .. }
        ) {
            return Err("Choose a design to open or edit.".into());
        }
        let mut reply = document(checkout, Command::Design { action })?;
        let mut design = if let Some(mut design) = reply.get_mut("design").map(Value::take) {
            design["history"] = reply["history"].take();
            design
        } else {
            reply
        };
        let html = design
            .as_object_mut()
            .and_then(|d| d.remove("html"))
            .ok_or("No design content.")?;
        let frames = crate::design::frames(html.as_str().ok_or("Expected design HTML.")?)?;
        design["frames"] = json!(frames);
        if params["preview"] == true {
            let slug = design["slug"]
                .as_str()
                .ok_or("Missing design name.")?
                .to_owned();
            let version = design["version"].as_i64().ok_or("Missing version.")?;
            let now = Instant::now();
            let mut previews = self.previews.lock().unwrap();
            previews.retain(|_, p| p.until > now);
            for frame in design["frames"].as_array_mut().unwrap() {
                let ticket = http::key()?;
                let preview = Preview {
                    until: now + Duration::from_secs(60),
                    checkout: checkout.into(),
                    slug: slug.clone(),
                    version,
                };
                previews.insert(ticket.clone(), preview);
                frame["src"] = json!(format!("/api/frame/{ticket}"));
            }
        }
        Ok(design)
    }
}
