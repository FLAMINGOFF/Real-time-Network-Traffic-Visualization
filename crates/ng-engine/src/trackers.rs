use ng_intel::TrackerList;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Serialize, Deserialize)]
struct List {
    name: String,
    enabled: bool,
    rules: TrackerList,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Trackers {
    lists: BTreeMap<u64, List>,
    next_id: u64,
}
impl Default for Trackers {
    fn default() -> Self {
        Self {
            lists: BTreeMap::from([(
                0,
                List {
                    name: "NetGlobe".into(),
                    enabled: true,
                    rules: TrackerList::builtin(),
                },
            )]),
            next_id: 1,
        }
    }
}
impl Trackers {
    pub fn refresh_builtin(&mut self) {
        if let Some(list) = self.lists.get_mut(&0) {
            list.rules = TrackerList::builtin();
        }
    }
    pub fn matches(&self, host: &str) -> bool {
        let mut hit = false;
        for list in self.lists.values().filter(|x| x.enabled) {
            match list.rules.decision(host) {
                Some(false) => return false,
                Some(true) => hit = true,
                None => {}
            }
        }
        hit
    }
    pub fn summary(&self) -> Value {
        json!(self.lists.iter().map(|(&id,l)|json!({"listId":id,"name":l.name,"source":if id==0{"builtin"}else{"import"},"enabled":l.enabled,"entries":l.rules.len()})).collect::<Vec<_>>())
    }
    pub fn change(&mut self, op: &str, args: &Value) -> Result<Value, String> {
        let id = if op == "trackers.import" {
            self.next_id
        } else {
            args["listId"].as_u64().ok_or("missing listId")?
        };
        if op != "trackers.import" && !self.lists.contains_key(&id) {
            return Err("unknown list".into());
        }
        match op {
            "trackers.set_enabled" => {
                self.lists.get_mut(&id).unwrap().enabled =
                    args["enabled"].as_bool().ok_or("missing enabled")?
            }
            "trackers.remove" if id != 0 => {
                self.lists.remove(&id);
            }
            "trackers.import" | "trackers.apply_update" if id != 0 => {
                if op == "trackers.import" && self.lists.len() >= 32 {
                    return Err("too many tracker lists".into());
                }
                let text = super::source::limited_file(
                    Path::new(args["path"].as_str().ok_or("missing path")?),
                    50 * 1024 * 1024,
                )?;
                let rules =
                    TrackerList::parse(std::str::from_utf8(&text).map_err(|_| "expected UTF-8")?)?;
                let count = self
                    .lists
                    .iter()
                    .filter(|(key, _)| **key != id)
                    .map(|(_, l)| l.rules.len())
                    .sum::<usize>()
                    + rules.len();
                if count > 2_000_000 {
                    return Err("tracker list capacity exceeded".into());
                }
                if let Some(list) = self.lists.get_mut(&id) {
                    list.rules = rules;
                } else {
                    let name = args["name"].as_str().unwrap_or("Local list");
                    if name.len() > 1024 {
                        return Err("list name too long".into());
                    }
                    self.lists.insert(
                        id,
                        List {
                            name: name.into(),
                            enabled: true,
                            rules,
                        },
                    );
                    self.next_id += 1;
                }
            }
            _ => return Err("operation unsupported on built-in list".into()),
        }
        Ok(json!({"listId":id}))
    }
}
