//! `localStorage` from the client's thread (RUST-PLAN.md 1.2): it is main-thread only, so the shell posts a snapshot
//! at start and every other tab's change (`ToClient::Storage`), and does the client's writes (`ToShell::StorageSet`,
//! `StorageRemove`). A write the browser refuses (full, blocked) comes back as `ToClient::StorageRefused` with what
//! is stored now, so the copy here never holds what the browser does not.

use crate::worker::{Link, ToClient, ToShell};
use std::collections::BTreeMap;

/// What a message from the shell changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Another tab wrote or removed `key`; `None`: it cleared everything.
    Changed(Option<String>),
    /// This tab's write of `key` was refused (and its fallback, if it had one).
    Refused(String),
}

/// The client's copy of `localStorage`.
#[derive(Default)]
pub struct Local {
    map: BTreeMap<String, String>,
    /// `None` natively (tests): writes stay here.
    link: Option<Link>,
    /// The fallback of a write not yet known to be refused (`set_or`), by key.
    fallback: BTreeMap<String, String>,
}

impl Local {
    pub fn new(snapshot: Vec<(String, String)>, link: Option<Link>) -> Local {
        Local {
            map: snapshot.into_iter().collect(),
            link,
            fallback: BTreeMap::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: String) {
        self.fallback.remove(key);
        self.write(key, value);
    }

    /// Writes `value`, or `fallback` if the browser refuses `value` (a blueprint without its picture).
    pub fn set_or(&mut self, key: &str, value: String, fallback: String) {
        self.fallback.insert(key.to_string(), fallback);
        self.write(key, value);
    }

    pub fn remove(&mut self, key: &str) {
        self.fallback.remove(key);
        self.map.remove(key);
        if let Some(link) = &self.link {
            link.to_shell(&ToShell::StorageRemove(key.to_string()));
        }
    }

    fn write(&mut self, key: &str, value: String) {
        if let Some(link) = &self.link {
            link.to_shell(&ToShell::StorageSet {
                key: key.to_string(),
                value: value.clone(),
            });
        }
        self.map.insert(key.to_string(), value);
    }

    /// Takes a storage message from the shell; `None` for any other message (or a refusal its fallback answers).
    pub fn heard(&mut self, message: &ToClient) -> Option<Heard> {
        let (key, value) = match message {
            ToClient::Storage { key: None, .. } => {
                self.map.clear();
                return Some(Heard::Changed(None));
            }
            ToClient::Storage {
                key: Some(key),
                value,
            }
            | ToClient::StorageRefused { key, value } => (key, value),
            _ => return None,
        };
        match value {
            Some(v) => self.map.insert(key.clone(), v.clone()),
            None => self.map.remove(key),
        };
        if !matches!(message, ToClient::StorageRefused { .. }) {
            return Some(Heard::Changed(Some(key.clone())));
        }
        if let Some(fallback) = self.fallback.remove(key) {
            self.write(key, fallback);
            return None;
        }
        Some(Heard::Refused(key.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_other_tabs() {
        let mut s = Local::new(vec![("a".into(), "1".into())], None);
        assert_eq!(s.get("a"), Some("1"));
        s.set("b", "2".into());
        assert_eq!(s.get("b"), Some("2"));
        let changed = s.heard(&ToClient::Storage {
            key: Some("a".into()),
            value: None,
        });
        assert_eq!(changed, Some(Heard::Changed(Some("a".into()))));
        assert_eq!(s.get("a"), None);
        let cleared = ToClient::Storage {
            key: None,
            value: None,
        };
        assert_eq!(s.heard(&cleared), Some(Heard::Changed(None)));
        assert_eq!(s.get("b"), None);
        assert_eq!(s.heard(&ToClient::Activated), None);
    }

    #[test]
    fn a_refused_write_takes_its_fallback_once() {
        let mut s = Local::new(vec![("k".into(), "old".into())], None);
        s.set_or("k", "big".into(), "small".into());
        assert_eq!(s.get("k"), Some("big"));
        let refused = ToClient::StorageRefused {
            key: "k".into(),
            value: Some("old".into()),
        };
        // (The fallback is written: nothing to tell.)
        assert_eq!(s.heard(&refused), None);
        assert_eq!(s.get("k"), Some("small"));
        // The fallback refused too: what is stored is "old", and the caller hears it.
        assert_eq!(s.heard(&refused), Some(Heard::Refused("k".into())));
        assert_eq!(s.get("k"), Some("old"));
        // A plain write drops an earlier fallback.
        s.set_or("k", "big".into(), "small".into());
        s.set("k", "plain".into());
        assert_eq!(s.heard(&refused), Some(Heard::Refused("k".into())));
    }
}
