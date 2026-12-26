//! Offline upscale reservations and references to digest-indexed local assets.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const VERSION: u32 = 1;
const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key([u8; 32]);

impl Key {
    /// Identifiers and canonical parameter bytes are hashed exactly as supplied.
    pub fn new(
        service: &str,
        source: [u8; 32],
        model: &str,
        version: &str,
        factor: u32,
        params: &[u8],
        mask: Option<[u8; 32]>,
    ) -> Option<Key> {
        if !(2..=16).contains(&factor)
            || [service, model, version].iter().any(|id| id.trim().is_empty())
        {
            return None;
        }

        let mut hash = Sha256::new();
        hash.update(b"tracedraw/upscale-cache/v1\0");
        for field in [
            service.as_bytes(),
            source.as_slice(),
            model.as_bytes(),
            version.as_bytes(),
            &factor.to_be_bytes(),
            params,
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field);
        }
        hash.update([u8::from(mask.is_some())]);
        if let Some(digest) = mask {
            hash.update(digest);
        }
        Some(Self(hash.finalize().into()))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Billing {
    Unknown,
    Charged,
    Uncharged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Miss,
    Hold(Billing),
    Hit([u8; 32], Billing),
}

// A hold alone cannot say whether a completion is still admissible.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum State {
    Reserved,
    Invalidated,
    Ready([u8; 32]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt {
    instance: u64,
    key: Key,
    serial: u64,
}

#[derive(Debug)]
pub struct Cache {
    instance: u64,
    last_serial: u64,
    entries: BTreeMap<Key, (u64, State, Billing)>,
}

impl Default for Cache {
    fn default() -> Self {
        // Reopening even an older snapshot must retire outstanding callbacks.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            instance: NEXT.fetch_add(1, Ordering::Relaxed),
            last_serial: 0,
            entries: BTreeMap::new(),
        }
    }
}

impl Cache {
    pub fn lookup(&self, key: Key) -> Decision {
        match self.entries.get(&key).copied() {
            None => Decision::Miss,
            Some((_, State::Ready(hash), billing)) => Decision::Hit(hash, billing),
            Some((_, _, billing)) => Decision::Hold(billing),
        }
    }

    /// Never evict a billing record to make room for another request.
    pub fn reserve(&mut self, key: Key) -> Option<Attempt> {
        if self.entries.len() >= MAX_ENTRIES || self.entries.contains_key(&key) {
            return None;
        }
        let serial = self.last_serial.checked_add(1)?;
        self.last_serial = serial;
        self.entries.insert(key, (serial, State::Reserved, Billing::Unknown));
        Some(Attempt { instance: self.instance, key, serial })
    }

    /// For a fresh reconciliation query, never to relabel an existing callback.
    pub fn attempt(&self, key: Key) -> Option<Attempt> {
        let &(serial, _, _) = self.entries.get(&key)?;
        Some(Attempt { instance: self.instance, key, serial })
    }

    pub fn complete(&mut self, attempt: Attempt, result_hash: [u8; 32], billing: Billing) -> bool {
        let Some((serial, state, current)) = self.entries.get_mut(&attempt.key) else {
            return false;
        };
        if self.instance != attempt.instance || *serial != attempt.serial {
            return false;
        }
        if *state != State::Reserved || (*current != Billing::Unknown && *current != billing) {
            return false;
        }
        *state = State::Ready(result_hash);
        *current = billing;
        true
    }

    pub fn reconcile(&mut self, attempt: Attempt, billing: Billing) -> bool {
        let Some((serial, state, current)) = self.entries.get_mut(&attempt.key) else {
            return false;
        };
        if self.instance != attempt.instance || *serial != attempt.serial || *current != Billing::Unknown || billing == Billing::Unknown {
            return false;
        }
        if billing == Billing::Uncharged && !matches!(state, State::Ready(_)) {
            self.entries.remove(&attempt.key);
        } else {
            *current = billing;
        }
        true
    }

    /// Close even an in-flight reservation. Only a confirmed uncharged request
    /// without a usable asset is equivalent to a miss.
    pub fn invalidate(&mut self, attempt: Attempt) -> bool {
        let Some((serial, state, billing)) = self.entries.get_mut(&attempt.key) else {
            return false;
        };
        if self.instance != attempt.instance || *serial != attempt.serial || *state == State::Invalidated {
            return false;
        }
        if *billing == Billing::Uncharged {
            self.entries.remove(&attempt.key);
        } else {
            *state = State::Invalidated;
        }
        true
    }

    pub fn export(&self) -> serde_json::Result<Vec<u8>> {
        let entries = self
            .entries
            .iter()
            .map(|(&Key(key), &(serial, state, billing))| Record { key, serial, state, billing })
            .collect();
        let bytes = serde_json::to_vec(&Snapshot {
            version: VERSION,
            last_serial: self.last_serial,
            entries,
        })?;
        if bytes.len() > MAX_BYTES {
            return Err(invalid("upscale cache exceeds byte limit"));
        }
        Ok(bytes)
    }

    pub fn restore(bytes: &[u8]) -> serde_json::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("upscale cache exceeds byte limit"));
        }
        // Serde also accepts positional arrays for structs. Require the
        // versioned object envelope before decoding its fields.
        if bytes.trim_ascii_start().first() != Some(&b'{') {
            return Err(invalid("expected an upscale cache object"));
        }
        let snapshot: Snapshot = serde_json::from_slice(bytes)?;
        if snapshot.version != VERSION || snapshot.entries.len() > MAX_ENTRIES {
            return Err(invalid("unsupported upscale cache version or entry count"));
        }
        let mut cache = Self { last_serial: snapshot.last_serial, ..Self::default() };
        for Record { key, serial, state, billing } in snapshot.entries {
            if serial == 0 || serial > cache.last_serial {
                return Err(invalid("invalid upscale attempt"));
            }
            if billing == Billing::Uncharged && !matches!(state, State::Ready(_)) {
                return Err(invalid("uncharged hold without an asset"));
            }
            if cache.entries.insert(Key(key), (serial, state, billing)).is_some() {
                return Err(invalid("duplicate upscale cache key"));
            }
        }
        Ok(cache)
    }
}

// Deserialize directly rather than through a JSON value, which would silently
// collapse duplicate object fields. A record list preserves duplicate keys too.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    last_serial: u64,
    entries: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    serial: u64,
    key: [u8; 32],
    state: State,
    billing: Billing,
}

fn invalid(message: &'static str) -> serde_json::Error {
    serde::de::Error::custom(message)
}

#[cfg(test)]
#[path = "upscale_cache_tests.rs"]
mod tests;
