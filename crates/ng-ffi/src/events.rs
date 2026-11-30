use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::Hasher;
use std::sync::mpsc::SyncSender;

pub(crate) struct Events<'a> {
    channel: &'a SyncSender<Vec<u8>>,
    sequence: u64,
    dropped: u64,
    app_metadata: HashMap<u32, (u64, u64)>,
}

impl<'a> Events<'a> {
    pub fn new(channel: &'a SyncSender<Vec<u8>>) -> Self {
        Self {
            channel,
            sequence: 0,
            dropped: 0,
            app_metadata: HashMap::new(),
        }
    }

    fn envelope(&mut self, kind: &str, data: Value) -> Vec<u8> {
        self.sequence += 1;
        json!({"type":kind,"seq":self.sequence,"data":data})
            .to_string()
            .into_bytes()
    }

    pub fn flush(&mut self) {
        if self.dropped > 0 {
            let message = self.envelope("events.overflow", json!({"dropped":self.dropped}));
            if self.channel.try_send(message).is_ok() {
                self.dropped = 0;
            }
        }
    }

    pub fn emit(&mut self, kind: &str, data: Value) {
        self.flush();
        let message = self.envelope(kind, data);
        if kind == "command.result" || kind == "engine.state" {
            // Receipts release temporary import files. Lifecycle events signal worker termination.
            let _ = self.channel.send(message);
        } else if self.channel.try_send(message).is_err() {
            self.dropped = self.dropped.saturating_add(1);
        }
    }
    pub fn query_result(&mut self, engine: &ng_engine::Engine, op: &str) {
        let reply = engine.query(&json!({"op":op}).to_string());
        if let Ok(mut value) = serde_json::from_str::<Value>(&reply)
            && value["ok"] == true
        {
            self.emit(op, value["result"].take());
        }
    }
    pub fn update_apps(&mut self, frame: &crate::model::NgFrame) {
        let seq = frame.header.seq;
        for app in &frame.apps {
            let group = frame.string_at(app.group_key);
            let name = frame.string_at(app.display_name);
            let icon = frame.string_at(app.icon_path);
            let mut digest = xxhash_rust::xxh64::Xxh64::new(0);
            for s in [group, name, icon] {
                digest.write_usize(s.len());
                digest.write(s.as_bytes());
            }
            digest.write(&[app.signing, app.flags, app.category, app.ui_presence]);
            digest.write_u32(app.color_override);
            let hash = digest.finish();
            if self
                .app_metadata
                .insert(app.app_id, (hash, seq))
                .is_none_or(|(old, _)| old != hash)
            {
                self.emit("app.updated",json!({"app":{"appId":app.app_id,"groupKey":group,"displayName":name,
                    "iconPath":icon,"signing":app.signing,"flags":app.flags,"colorIndex":app.color_index,
                    "colorOverride":app.color_override,"category":app.category,"uiPresence":app.ui_presence}}));
            }
        }
        self.app_metadata.retain(|_, (_, last)| *last == seq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_full_queue_reports_loss_after_space_is_available() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let mut events = Events::new(&tx);
        events.emit("source.status", Value::Null);
        events.emit("alert.new", Value::Null);
        rx.recv().unwrap();
        events.flush();
        let overflow: Value = serde_json::from_slice(&rx.recv().unwrap()).unwrap();
        assert_eq!(overflow["type"], "events.overflow");
        assert_eq!(overflow["data"]["dropped"], 1);
    }
}
