use serde_json::{Value, json};
use std::sync::mpsc::SyncSender;

pub(crate) struct Events<'a> {
    channel: &'a SyncSender<Vec<u8>>,
    sequence: u64,
    dropped: u64,
}

impl<'a> Events<'a> {
    pub fn new(channel: &'a SyncSender<Vec<u8>>) -> Self {
        Self {
            channel,
            sequence: 0,
            dropped: 0,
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
        if kind == "command.result" {
            // Swift uses the receipt to determine when it can drop temporary import files.
            let _ = self.channel.send(message);
        } else if self.channel.try_send(message).is_err() {
            self.dropped = self.dropped.saturating_add(1);
        }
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
