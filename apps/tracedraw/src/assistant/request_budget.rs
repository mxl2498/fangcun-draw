//! The request budget ledger (E39).
//!
//! Pure logic only: no interface, no network, no filesystem, no clock and
//! no paid call. The host injects the price table and the day key, so this
//! module never reads a system time (which panics in the browser build).
//!
//! What it keeps:
//! - one ledger entry per accepted request: time, service, model, quantity
//!   and estimated cost. Nothing else: no key, no prompt, no free text;
//! - per-service request counts, quantities and estimated cost totals;
//! - a daily total (reset when the caller's day key changes) and a session
//!   total (never reset by a day change, only by [`RequestBudget::clear`]);
//! - a daily cap, a session cap and a threshold ratio, with an explicit
//!   outcome for every request: allowed, allowed with a threshold reminder,
//!   or refused because a cap would be exceeded. A refused request is not
//!   billed and does not enter the history.
//!
//! Persistence is a strict text format ([`RequestBudget::to_json`] and
//! [`RequestBudget::from_json`]) with a version field. Only the five entry
//! fields above, the totals and the caps are ever written. Storing the text
//! in a file or in browser storage is the host's job.

use serde_json::{Map, Number, Value};

/// The only format version this build reads and writes.
pub const FORMAT_VERSION: u64 = 1;
/// Longest accepted service or model name, in bytes.
pub const MAX_NAME_LEN: usize = 64;
/// Longest accepted run of ASCII letters and digits inside a name. A longer
/// run is treated as a key body.
pub const MAX_NAME_RUN: usize = 24;
/// Most entries the history holds; the oldest entry is dropped first.
pub const MAX_HISTORY: usize = 2048;
/// Most distinct services the ledger tracks.
pub const MAX_SERVICES: usize = 256;
/// Largest accepted quantity of one request.
pub const MAX_QUANTITY: u64 = 1_000_000_000_000;
/// Longest accepted persisted text, in bytes.
pub const MAX_PERSISTED_BYTES: usize = 1_048_576;
/// The threshold ratio used until the host sets one.
pub const DEFAULT_THRESHOLD_RATIO: f64 = 0.8;
/// Milliseconds in one day, for hosts that derive the day key from a
/// timestamp.
pub const MS_PER_DAY: u64 = 86_400_000;

/// Markers that make a name look like a secret. Compared in lower case.
const SECRET_MARKERS: [&str; 8] = [
    "sk-",
    "bearer",
    "apikey",
    "api_key",
    "api-key",
    "secret",
    "authorization",
    "-----begin",
];

const TOP_LEVEL_KEYS: [&str; 7] = [
    "version",
    "day_key",
    "daily_total",
    "session_total",
    "caps",
    "services",
    "history",
];
const CAP_KEYS: [&str; 3] = ["daily", "session", "threshold_ratio"];
const SERVICE_KEYS: [&str; 4] = ["service", "requests", "quantity", "cost"];
const ENTRY_KEYS: [&str; 5] = ["time_ms", "service", "model", "quantity", "cost"];

/// One accepted request. Five fields, nothing else.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerEntry {
    /// A caller-supplied timestamp in milliseconds. Never read from a clock.
    pub time_ms: u64,
    pub service: String,
    pub model: String,
    pub quantity: u64,
    /// The estimated cost, rounded to six decimals.
    pub cost: f64,
}

/// What one service has cost so far in this session.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceTotals {
    pub service: String,
    pub requests: u64,
    pub quantity: u64,
    pub cost: f64,
}

/// Which cap an outcome talks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapKind {
    Daily,
    Session,
}

impl CapKind {
    /// The cap's name in logs and in the persisted text.
    pub fn name(self) -> &'static str {
        match self {
            CapKind::Daily => "daily",
            CapKind::Session => "session",
        }
    }
}

/// The caps and the reminder threshold. `None` means no cap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caps {
    pub daily: Option<f64>,
    pub session: Option<f64>,
    /// A reminder fires once a total reaches `cap * threshold_ratio`.
    pub threshold_ratio: f64,
}

impl Default for Caps {
    fn default() -> Self {
        Caps {
            daily: None,
            session: None,
            threshold_ratio: DEFAULT_THRESHOLD_RATIO,
        }
    }
}

/// What the ledger decided about one request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// Recorded, and no cap has reached its threshold.
    Allowed { cost: f64 },
    /// Recorded, and a cap reached its threshold. `spent` is the total
    /// after this request and `remaining` what the cap still allows.
    ThresholdReached {
        cap: CapKind,
        limit: f64,
        spent: f64,
        remaining: f64,
        cost: f64,
    },
    /// Not recorded and not billed. `spent` is the unchanged total before
    /// the request and `requested` what the request would have cost.
    Refused {
        cap: CapKind,
        limit: f64,
        spent: f64,
        requested: f64,
    },
}

impl Outcome {
    /// Whether the request was recorded and billed.
    pub fn is_billed(&self) -> bool {
        !matches!(self, Outcome::Refused { .. })
    }
}

/// Why a request, a cap, a price or persisted text was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetError {
    /// Empty, or with a character a service or model name may not hold.
    InvalidName,
    NameTooLong,
    /// The name looks like a key or another secret.
    SecretLike,
    InvalidQuantity,
    InvalidCap,
    InvalidRatio,
    InvalidPrice,
    TooManyServices,
    Malformed,
    UnsupportedVersion,
    TooLarge,
}

impl std::fmt::Display for BudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            BudgetError::InvalidName => {
                "the service or model name is empty or holds a character that is not allowed"
            }
            BudgetError::NameTooLong => "the service or model name is longer than 64 bytes",
            BudgetError::SecretLike => "the service or model name looks like a key or a secret",
            BudgetError::InvalidQuantity => "the quantity is zero or larger than 1000000000000",
            BudgetError::InvalidCap => "a cap is negative or not a finite number",
            BudgetError::InvalidRatio => "the threshold ratio is not above 0 and at most 1",
            BudgetError::InvalidPrice => "a price is negative or not a finite number",
            BudgetError::TooManyServices => "the ledger already tracks 256 services or prices",
            BudgetError::Malformed => "the persisted budget is malformed",
            BudgetError::UnsupportedVersion => "the persisted budget has another format version",
            BudgetError::TooLarge => "the persisted budget is larger than this build accepts",
        };
        f.write_str(text)
    }
}

impl std::error::Error for BudgetError {}

/// The ledger: caps, price table, totals, per-service counters and history.
#[derive(Debug, Clone, Default)]
pub struct RequestBudget {
    caps: Caps,
    model_prices: Vec<(String, f64)>,
    service_prices: Vec<(String, f64)>,
    day_key: u64,
    daily_total: f64,
    session_total: f64,
    services: Vec<ServiceTotals>,
    history: Vec<LedgerEntry>,
}

/// Why a name is refused, if it is.
fn name_problem(name: &str) -> Option<BudgetError> {
    if name.is_empty() {
        return Some(BudgetError::InvalidName);
    }
    if name.len() > MAX_NAME_LEN {
        return Some(BudgetError::NameTooLong);
    }
    let allowed = name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/'));
    if !allowed {
        return Some(BudgetError::InvalidName);
    }
    let lower = name.to_lowercase();
    if SECRET_MARKERS.iter().any(|marker| lower.contains(marker)) {
        return Some(BudgetError::SecretLike);
    }
    if longest_alnum_run(name) > MAX_NAME_RUN {
        return Some(BudgetError::SecretLike);
    }
    None
}

fn longest_alnum_run(name: &str) -> usize {
    let mut best = 0usize;
    let mut current = 0usize;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            current += 1;
            if current > best {
                best = current;
            }
        } else {
            current = 0;
        }
    }
    best
}

fn round6(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    (value * 1_000_000.0).round() / 1_000_000.0
}

fn check_request(service: &str, model: &str, quantity: u64) -> Result<(), BudgetError> {
    if let Some(error) = name_problem(service) {
        return Err(error);
    }
    if let Some(error) = name_problem(model) {
        return Err(error);
    }
    if quantity == 0 || quantity > MAX_QUANTITY {
        return Err(BudgetError::InvalidQuantity);
    }
    Ok(())
}

fn check_caps(daily: Option<f64>, session: Option<f64>, ratio: f64) -> Result<(), BudgetError> {
    for limit in [daily, session].into_iter().flatten() {
        if !limit.is_finite() || limit < 0.0 {
            return Err(BudgetError::InvalidCap);
        }
    }
    if !ratio.is_finite() || ratio <= 0.0 || ratio > 1.0 {
        return Err(BudgetError::InvalidRatio);
    }
    Ok(())
}

fn number(value: f64) -> Value {
    match Number::from_f64(value) {
        Some(n) => Value::Number(n),
        None => Value::from(0.0),
    }
}

fn u64_field(map: &Map<String, Value>, key: &str) -> Result<u64, BudgetError> {
    map.get(key)
        .and_then(Value::as_u64)
        .ok_or(BudgetError::Malformed)
}

fn f64_field(map: &Map<String, Value>, key: &str) -> Result<f64, BudgetError> {
    let value = map
        .get(key)
        .and_then(Value::as_f64)
        .ok_or(BudgetError::Malformed)?;
    if !value.is_finite() || value < 0.0 {
        return Err(BudgetError::Malformed);
    }
    Ok(value)
}

fn optional_f64(map: &Map<String, Value>, key: &str) -> Result<Option<f64>, BudgetError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => f64_field(map, key).map(Some),
    }
}

fn str_field<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a str, BudgetError> {
    map.get(key)
        .and_then(Value::as_str)
        .ok_or(BudgetError::Malformed)
}

fn unknown_key(map: &Map<String, Value>, allowed: &[&str]) -> bool {
    map.keys().any(|key| !allowed.contains(&key.as_str()))
}

impl RequestBudget {
    /// An empty ledger with no caps, no prices and no entries.
    pub fn new() -> Self {
        RequestBudget::default()
    }

    /// The day key a timestamp falls in, for hosts without a calendar.
    pub fn day_key_of(time_ms: u64) -> u64 {
        time_ms / MS_PER_DAY
    }

    /// Set the daily cap, the session cap and the threshold ratio. A cap of
    /// `None` removes that cap. Nothing is changed when a value is refused.
    pub fn set_caps(
        &mut self,
        daily: Option<f64>,
        session: Option<f64>,
        threshold_ratio: f64,
    ) -> Result<(), BudgetError> {
        check_caps(daily, session, threshold_ratio)?;
        self.caps = Caps {
            daily,
            session,
            threshold_ratio,
        };
        Ok(())
    }

    pub fn caps(&self) -> Caps {
        self.caps
    }

    /// The price of one unit of `model`, used before the service price.
    pub fn set_model_price(&mut self, model: &str, per_unit: f64) -> Result<(), BudgetError> {
        self.set_price(true, model, per_unit)
    }

    /// The price of one unit of `service`, used when the model has none.
    pub fn set_service_price(&mut self, service: &str, per_unit: f64) -> Result<(), BudgetError> {
        self.set_price(false, service, per_unit)
    }

    fn set_price(&mut self, by_model: bool, name: &str, per_unit: f64) -> Result<(), BudgetError> {
        if let Some(error) = name_problem(name) {
            return Err(error);
        }
        if !per_unit.is_finite() || per_unit < 0.0 {
            return Err(BudgetError::InvalidPrice);
        }
        let table = if by_model {
            &mut self.model_prices
        } else {
            &mut self.service_prices
        };
        let position = table.iter().position(|(known, _)| known == name);
        match position {
            Some(index) => {
                if let Some(slot) = table.get_mut(index) {
                    slot.1 = per_unit;
                }
                Ok(())
            }
            None => {
                if table.len() >= MAX_SERVICES {
                    return Err(BudgetError::TooManyServices);
                }
                table.push((name.to_string(), per_unit));
                Ok(())
            }
        }
    }

    /// What a request would cost without recording it. Zero when neither
    /// the model nor the service has a price.
    pub fn estimate(&self, service: &str, model: &str, quantity: u64) -> Result<f64, BudgetError> {
        check_request(service, model, quantity)?;
        Ok(self.cost_of(service, model, quantity))
    }

    fn cost_of(&self, service: &str, model: &str, quantity: u64) -> f64 {
        let by_model = self
            .model_prices
            .iter()
            .find(|(name, _)| name == model)
            .map(|(_, price)| *price);
        let by_service = self
            .service_prices
            .iter()
            .find(|(name, _)| name == service)
            .map(|(_, price)| *price);
        let unit = by_model.or(by_service).unwrap_or(0.0);
        round6(unit * quantity as f64)
    }

    /// Record one request. `day_key` is the caller's own day number: when
    /// it differs from the stored one the daily total starts again at zero
    /// while the session total, the per-service counters and the history
    /// stay. A refused request changes neither the totals nor the history.
    pub fn record(
        &mut self,
        day_key: u64,
        time_ms: u64,
        service: &str,
        model: &str,
        quantity: u64,
    ) -> Result<Outcome, BudgetError> {
        check_request(service, model, quantity)?;
        let known = self.services.iter().any(|totals| totals.service == service);
        if !known && self.services.len() >= MAX_SERVICES {
            return Err(BudgetError::TooManyServices);
        }
        let cost = self.cost_of(service, model, quantity);

        if day_key != self.day_key {
            self.day_key = day_key;
            self.daily_total = 0.0;
        }
        let new_daily = round6(self.daily_total + cost);
        let new_session = round6(self.session_total + cost);

        if let Some(limit) = self.caps.daily {
            if new_daily > limit {
                return Ok(Outcome::Refused {
                    cap: CapKind::Daily,
                    limit,
                    spent: self.daily_total,
                    requested: cost,
                });
            }
        }
        if let Some(limit) = self.caps.session {
            if new_session > limit {
                return Ok(Outcome::Refused {
                    cap: CapKind::Session,
                    limit,
                    spent: self.session_total,
                    requested: cost,
                });
            }
        }

        self.daily_total = new_daily;
        self.session_total = new_session;
        let position = self
            .services
            .iter()
            .position(|totals| totals.service == service);
        match position {
            Some(index) => {
                if let Some(totals) = self.services.get_mut(index) {
                    totals.requests += 1;
                    totals.quantity += quantity;
                    totals.cost = round6(totals.cost + cost);
                }
            }
            None => self.services.push(ServiceTotals {
                service: service.to_string(),
                requests: 1,
                quantity,
                cost,
            }),
        }
        if self.history.len() >= MAX_HISTORY {
            self.history.remove(0);
        }
        self.history.push(LedgerEntry {
            time_ms,
            service: service.to_string(),
            model: model.to_string(),
            quantity,
            cost,
        });

        // The cap with the highest usage ratio is the one reported; a tie
        // keeps the daily cap.
        let mut best: Option<(f64, CapKind, f64, f64)> = None;
        for (cap, limit, total) in [
            (CapKind::Daily, self.caps.daily, self.daily_total),
            (CapKind::Session, self.caps.session, self.session_total),
        ] {
            if let Some(limit) = limit {
                if limit > 0.0 && total >= limit * self.caps.threshold_ratio {
                    let ratio = total / limit;
                    let better = match best {
                        None => true,
                        Some((best_ratio, _, _, _)) => ratio > best_ratio,
                    };
                    if better {
                        best = Some((ratio, cap, limit, total));
                    }
                }
            }
        }
        match best {
            Some((_, cap, limit, spent)) => Ok(Outcome::ThresholdReached {
                cap,
                limit,
                spent,
                remaining: (limit - spent).max(0.0),
                cost,
            }),
            None => Ok(Outcome::Allowed { cost }),
        }
    }

    /// The day key the ledger is on.
    pub fn day_key(&self) -> u64 {
        self.day_key
    }

    /// The estimated cost of the current day.
    pub fn daily_total(&self) -> f64 {
        self.daily_total
    }

    /// The estimated cost of the whole session.
    pub fn session_total(&self) -> f64 {
        self.session_total
    }

    /// Requests accepted in the whole session, across all services.
    pub fn total_requests(&self) -> u64 {
        self.services.iter().map(|totals| totals.requests).sum()
    }

    pub fn service_totals(&self) -> &[ServiceTotals] {
        &self.services
    }

    pub fn service_total(&self, service: &str) -> Option<&ServiceTotals> {
        self.services
            .iter()
            .find(|totals| totals.service == service)
    }

    /// The entries, oldest first.
    pub fn history(&self) -> &[LedgerEntry] {
        &self.history
    }

    /// Empty the history and every counter. Caps, prices and the day key
    /// stay.
    pub fn clear(&mut self) {
        self.history.clear();
        self.services.clear();
        self.daily_total = 0.0;
        self.session_total = 0.0;
    }

    /// The whole ledger as strict text. Only caps, totals, per-service
    /// counters and the five entry fields are written; prices are the
    /// host's and are not stored.
    pub fn to_json(&self) -> String {
        let mut root = Map::new();
        root.insert("version".to_string(), Value::from(FORMAT_VERSION));
        root.insert("day_key".to_string(), Value::from(self.day_key));
        root.insert("daily_total".to_string(), number(self.daily_total));
        root.insert("session_total".to_string(), number(self.session_total));

        let mut caps = Map::new();
        caps.insert(
            "daily".to_string(),
            self.caps.daily.map_or(Value::Null, number),
        );
        caps.insert(
            "session".to_string(),
            self.caps.session.map_or(Value::Null, number),
        );
        caps.insert(
            "threshold_ratio".to_string(),
            number(self.caps.threshold_ratio),
        );
        root.insert("caps".to_string(), Value::Object(caps));

        let services: Vec<Value> = self
            .services
            .iter()
            .map(|totals| {
                let mut map = Map::new();
                map.insert(
                    "service".to_string(),
                    Value::from(totals.service.as_str()),
                );
                map.insert("requests".to_string(), Value::from(totals.requests));
                map.insert("quantity".to_string(), Value::from(totals.quantity));
                map.insert("cost".to_string(), number(totals.cost));
                Value::Object(map)
            })
            .collect();
        root.insert("services".to_string(), Value::Array(services));

        let history: Vec<Value> = self
            .history
            .iter()
            .map(|entry| {
                let mut map = Map::new();
                map.insert("time_ms".to_string(), Value::from(entry.time_ms));
                map.insert("service".to_string(), Value::from(entry.service.as_str()));
                map.insert("model".to_string(), Value::from(entry.model.as_str()));
                map.insert("quantity".to_string(), Value::from(entry.quantity));
                map.insert("cost".to_string(), number(entry.cost));
                Value::Object(map)
            })
            .collect();
        root.insert("history".to_string(), Value::Array(history));

        Value::Object(root).to_string()
    }

    /// Read back what [`RequestBudget::to_json`] wrote. Unknown fields,
    /// missing fields, wrong types, negative or non-finite numbers, a
    /// secret-like name, more entries than the history holds and oversized
    /// text are all refused; nothing is truncated and nothing panics.
    pub fn from_json(text: &str) -> Result<Self, BudgetError> {
        if text.len() > MAX_PERSISTED_BYTES {
            return Err(BudgetError::TooLarge);
        }
        let value: Value = serde_json::from_str(text).map_err(|_| BudgetError::Malformed)?;
        let root = value.as_object().ok_or(BudgetError::Malformed)?;
        if unknown_key(root, &TOP_LEVEL_KEYS) {
            return Err(BudgetError::Malformed);
        }
        let version = root
            .get("version")
            .and_then(Value::as_u64)
            .ok_or(BudgetError::Malformed)?;
        if version != FORMAT_VERSION {
            return Err(BudgetError::UnsupportedVersion);
        }
        let day_key = u64_field(root, "day_key")?;
        let daily_total = f64_field(root, "daily_total")?;
        let session_total = f64_field(root, "session_total")?;

        let caps_map = root
            .get("caps")
            .and_then(Value::as_object)
            .ok_or(BudgetError::Malformed)?;
        if unknown_key(caps_map, &CAP_KEYS) {
            return Err(BudgetError::Malformed);
        }
        let daily = optional_f64(caps_map, "daily")?;
        let session = optional_f64(caps_map, "session")?;
        let threshold_ratio = f64_field(caps_map, "threshold_ratio")?;
        check_caps(daily, session, threshold_ratio)?;

        let service_values = root
            .get("services")
            .and_then(Value::as_array)
            .ok_or(BudgetError::Malformed)?;
        if service_values.len() > MAX_SERVICES {
            return Err(BudgetError::TooManyServices);
        }
        let mut services: Vec<ServiceTotals> = Vec::new();
        for item in service_values {
            let map = item.as_object().ok_or(BudgetError::Malformed)?;
            if unknown_key(map, &SERVICE_KEYS) {
                return Err(BudgetError::Malformed);
            }
            let service = str_field(map, "service")?;
            if let Some(error) = name_problem(service) {
                return Err(error);
            }
            let requests = u64_field(map, "requests")?;
            let quantity = u64_field(map, "quantity")?;
            if requests == 0 || quantity == 0 || quantity > MAX_QUANTITY {
                return Err(BudgetError::Malformed);
            }
            if services.iter().any(|known| known.service == service) {
                return Err(BudgetError::Malformed);
            }
            services.push(ServiceTotals {
                service: service.to_string(),
                requests,
                quantity,
                cost: f64_field(map, "cost")?,
            });
        }

        let history_values = root
            .get("history")
            .and_then(Value::as_array)
            .ok_or(BudgetError::Malformed)?;
        if history_values.len() > MAX_HISTORY {
            return Err(BudgetError::TooLarge);
        }
        let mut history: Vec<LedgerEntry> = Vec::new();
        for item in history_values {
            let map = item.as_object().ok_or(BudgetError::Malformed)?;
            if unknown_key(map, &ENTRY_KEYS) {
                return Err(BudgetError::Malformed);
            }
            let service = str_field(map, "service")?;
            let model = str_field(map, "model")?;
            if let Some(error) = name_problem(service) {
                return Err(error);
            }
            if let Some(error) = name_problem(model) {
                return Err(error);
            }
            let quantity = u64_field(map, "quantity")?;
            if quantity == 0 || quantity > MAX_QUANTITY {
                return Err(BudgetError::Malformed);
            }
            history.push(LedgerEntry {
                time_ms: u64_field(map, "time_ms")?,
                service: service.to_string(),
                model: model.to_string(),
                quantity,
                cost: f64_field(map, "cost")?,
            });
        }

        Ok(RequestBudget {
            caps: Caps {
                daily,
                session,
                threshold_ratio,
            },
            model_prices: Vec::new(),
            service_prices: Vec::new(),
            day_key,
            daily_total,
            session_total,
            services,
            history,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 20_000;

    fn priced() -> RequestBudget {
        let mut budget = RequestBudget::new();
        budget.set_model_price("detail", 0.5).expect("a model price");
        budget.set_service_price("upscale", 0.25).expect("a service price");
        budget
    }

    fn record_ok(budget: &mut RequestBudget, service: &str, model: &str, quantity: u64) -> f64 {
        match budget
            .record(DAY, 1_000 + budget.history().len() as u64, service, model, quantity)
            .expect("a valid request")
        {
            Outcome::Allowed { cost } => cost,
            Outcome::ThresholdReached { cost, .. } => cost,
            Outcome::Refused { .. } => panic!("the request was refused"),
        }
    }

    #[test]
    fn counts_and_costs_are_exact_and_match_the_history() {
        let mut budget = priced();
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 2), 1.0);
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 1), 0.5);
        assert_eq!(record_ok(&mut budget, "upscale", "other", 4), 1.0);
        assert_eq!(record_ok(&mut budget, "trace", "detail", 3), 1.5);

        let upscale = budget.service_total("upscale").expect("the upscale totals");
        assert_eq!(upscale.requests, 3);
        assert_eq!(upscale.quantity, 7);
        assert_eq!(upscale.cost, 2.5);
        let trace = budget.service_total("trace").expect("the trace totals");
        assert_eq!((trace.requests, trace.quantity, trace.cost), (1, 3, 1.5));
        assert_eq!(budget.total_requests(), 4);
        assert_eq!(budget.daily_total(), 4.0);
        assert_eq!(budget.session_total(), 4.0);

        // The totals are the history, entry by entry.
        let history = budget.history();
        assert_eq!(history.len(), 4);
        let sum: f64 = history.iter().map(|entry| entry.cost).sum();
        assert_eq!(sum, budget.session_total());
        let quantity: u64 = history.iter().map(|entry| entry.quantity).sum();
        assert_eq!(quantity, 10);
        let per_service: f64 = budget
            .service_totals()
            .iter()
            .map(|totals| totals.cost)
            .sum();
        assert_eq!(per_service, budget.session_total());
    }

    #[test]
    fn a_request_without_a_price_is_counted_at_zero_cost() {
        let mut budget = RequestBudget::new();
        assert_eq!(record_ok(&mut budget, "chat", "unknown", 5), 0.0);
        assert_eq!(budget.total_requests(), 1);
        assert_eq!(budget.session_total(), 0.0);
        assert_eq!(budget.history().len(), 1);
    }

    #[test]
    fn the_daily_cap_refuses_an_over_limit_request_without_billing_it() {
        let mut budget = priced();
        budget.set_caps(Some(1.0), None, 0.8).expect("caps");
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 2), 1.0);

        let outcome = budget
            .record(DAY, 2_000, "upscale", "detail", 1)
            .expect("a valid request");
        assert_eq!(
            outcome,
            Outcome::Refused {
                cap: CapKind::Daily,
                limit: 1.0,
                spent: 1.0,
                requested: 0.5,
            }
        );
        assert!(!outcome.is_billed());
        assert_eq!(budget.daily_total(), 1.0);
        assert_eq!(budget.session_total(), 1.0);
        assert_eq!(budget.history().len(), 1);
        assert_eq!(budget.total_requests(), 1);
    }

    #[test]
    fn the_session_cap_refuses_an_over_limit_request_without_billing_it() {
        let mut budget = priced();
        budget.set_caps(None, Some(1.0), 0.8).expect("caps");
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 2), 1.0);

        let outcome = budget
            .record(DAY, 2_000, "upscale", "detail", 1)
            .expect("a valid request");
        assert_eq!(
            outcome,
            Outcome::Refused {
                cap: CapKind::Session,
                limit: 1.0,
                spent: 1.0,
                requested: 0.5,
            }
        );
        assert_eq!(budget.session_total(), 1.0);
        assert_eq!(budget.history().len(), 1);
        assert_eq!(
            budget.service_total("upscale").expect("the totals").requests,
            1
        );
    }

    #[test]
    fn the_threshold_reminder_fires_at_the_ratio_and_not_below() {
        let mut budget = priced();
        budget.set_caps(Some(10.0), None, 0.8).expect("caps");

        // 7.5 is below 8.0: allowed without a reminder.
        assert_eq!(
            budget
                .record(DAY, 1_000, "upscale", "detail", 15)
                .expect("a valid request"),
            Outcome::Allowed { cost: 7.5 }
        );
        // 8.0 is exactly the threshold.
        assert_eq!(
            budget
                .record(DAY, 2_000, "upscale", "detail", 1)
                .expect("a valid request"),
            Outcome::ThresholdReached {
                cap: CapKind::Daily,
                limit: 10.0,
                spent: 8.0,
                remaining: 2.0,
                cost: 0.5,
            }
        );
        assert!(budget
            .record(DAY, 3_000, "upscale", "detail", 1)
            .expect("a valid request")
            .is_billed());
        assert_eq!(budget.daily_total(), 8.5);
    }

    #[test]
    fn the_busiest_cap_is_the_one_reported() {
        let mut budget = priced();
        budget.set_caps(Some(10.0), Some(2.0), 0.5).expect("caps");
        assert_eq!(
            budget
                .record(DAY, 1_000, "upscale", "detail", 2)
                .expect("a valid request"),
            Outcome::ThresholdReached {
                cap: CapKind::Session,
                limit: 2.0,
                spent: 1.0,
                remaining: 1.0,
                cost: 1.0,
            }
        );
    }

    #[test]
    fn a_new_day_resets_the_daily_total_and_keeps_the_session_and_history() {
        let mut budget = priced();
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 2), 1.0);
        let before = budget.history().len();
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 2), 1.0);
        assert_eq!(budget.daily_total(), 2.0);
        assert_eq!(budget.session_total(), 2.0);

        // The same day key keeps the daily total.
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 1), 0.5);
        assert_eq!(budget.daily_total(), 2.5);

        let outcome = budget
            .record(DAY + 1, 9_000, "upscale", "detail", 1)
            .expect("a valid request");
        assert_eq!(outcome, Outcome::Allowed { cost: 0.5 });
        assert_eq!(budget.day_key(), DAY + 1);
        assert_eq!(budget.daily_total(), 0.5);
        assert_eq!(budget.session_total(), 3.0);
        assert_eq!(budget.history().len(), before + 3);
        assert_eq!(
            budget.service_total("upscale").expect("the totals").requests,
            4
        );
    }

    #[test]
    fn the_history_is_bounded_and_the_oldest_entries_go_first() {
        let mut budget = priced();
        for index in 0..(MAX_HISTORY + 10) {
            let time_ms = 1_000 + index as u64;
            assert!(budget
                .record(DAY, time_ms, "upscale", "detail", 1)
                .expect("a valid request")
                .is_billed());
            assert!(budget.history().len() <= MAX_HISTORY);
        }
        assert_eq!(budget.history().len(), MAX_HISTORY);
        // The ten oldest entries went, so the eleventh is now the first.
        let first = budget.history().first().expect("the oldest kept entry");
        assert_eq!(first.time_ms, 1_010);
        let last = budget
            .history()
            .get(MAX_HISTORY - 1)
            .expect("the newest entry");
        assert_eq!(last.time_ms, 1_000 + (MAX_HISTORY + 9) as u64);
        // The counters keep every request, not only the kept entries.
        assert_eq!(budget.total_requests(), (MAX_HISTORY + 10) as u64);
    }

    #[test]
    fn clearing_empties_the_history_and_the_counters() {
        let mut budget = priced();
        budget.set_caps(Some(10.0), Some(10.0), 0.8).expect("caps");
        record_ok(&mut budget, "upscale", "detail", 2);
        record_ok(&mut budget, "trace", "detail", 1);
        budget.clear();

        assert!(budget.history().is_empty());
        assert!(budget.service_totals().is_empty());
        assert_eq!(budget.total_requests(), 0);
        assert_eq!(budget.daily_total(), 0.0);
        assert_eq!(budget.session_total(), 0.0);
        assert_eq!(
            budget.caps(),
            Caps {
                daily: Some(10.0),
                session: Some(10.0),
                threshold_ratio: 0.8,
            }
        );
        // The ledger is usable again after clearing.
        assert_eq!(record_ok(&mut budget, "upscale", "detail", 1), 0.5);
        assert_eq!(budget.history().len(), 1);
    }

    #[test]
    fn a_round_trip_keeps_caps_totals_and_history() {
        let mut budget = priced();
        budget.set_caps(Some(5.0), Some(20.0), 0.6).expect("caps");
        record_ok(&mut budget, "upscale", "detail", 2);
        record_ok(&mut budget, "trace", "other", 3);
        budget
            .record(DAY + 1, 5_000, "upscale", "other", 4)
            .expect("a valid request");

        let text = budget.to_json();
        let restored = RequestBudget::from_json(&text).expect("the text this module wrote");

        assert_eq!(restored.caps(), budget.caps());
        assert_eq!(restored.day_key(), budget.day_key());
        assert_eq!(restored.daily_total(), budget.daily_total());
        assert_eq!(restored.session_total(), budget.session_total());
        assert_eq!(restored.service_totals(), budget.service_totals());
        assert_eq!(restored.history(), budget.history());
        assert_eq!(restored.to_json(), text);
        // Prices are the host's and are not stored.
        assert_eq!(restored.estimate("upscale", "detail", 1), Ok(0.0));
    }

    #[test]
    fn malformed_and_oversized_data_is_refused_without_panicking() {
        let good = priced().to_json();
        let mut samples: Vec<String> = vec![
            String::new(),
            "not json".to_string(),
            "[]".to_string(),
            "{}".to_string(),
            good.replace("\"version\":1", "\"version\":2"),
            good.replace("\"caps\"", "\"capz\""),
            good.replace("\"day_key\":0", "\"day_key\":-1"),
            good.replace("\"daily_total\":0.0", "\"daily_total\":-1.0"),
            good.replace("\"history\":[]", "\"history\":[{\"time_ms\":1}]"),
            good.replace("\"history\":[]", "\"history\":[{\"time_ms\":1,\"service\":\"upscale\",\"model\":\"detail\",\"quantity\":1,\"cost\":0.5,\"prompt\":\"a cat\"}]"),
            good.replace("\"history\":[]", "\"history\":[{\"time_ms\":1,\"service\":\"sk-live-abcdef\",\"model\":\"detail\",\"quantity\":1,\"cost\":0.5}]"),
            good.replace("\"services\":[]", "\"services\":[{\"service\":\"upscale\",\"requests\":0,\"quantity\":1,\"cost\":0.5}]"),
            format!("{good}{}", " ".repeat(MAX_PERSISTED_BYTES)),
        ];
        samples.push("{\"version\":1}".to_string());
        for sample in &samples {
            assert!(
                RequestBudget::from_json(sample).is_err(),
                "accepted {sample:?}"
            );
        }
        assert_eq!(
            RequestBudget::from_json(&good)
                .expect("the text this module wrote")
                .to_json(),
            good
        );
    }

    #[test]
    fn a_history_longer_than_the_bound_is_refused() {
        let text = priced().to_json();
        let entry = "{\"time_ms\":1,\"service\":\"upscale\",\"model\":\"detail\",\"quantity\":1,\"cost\":0.5}";
        let many = vec![entry; MAX_HISTORY + 1].join(",");
        let oversized = text.replace("\"history\":[]", &format!("\"history\":[{many}]"));
        assert_ne!(oversized, text, "the replacement must apply");
        assert!(matches!(
            RequestBudget::from_json(&oversized),
            Err(BudgetError::TooLarge)
        ));
    }

    #[test]
    fn secret_like_and_over_long_names_are_refused() {
        let mut budget = priced();
        for bad in [
            "sk-live-abcdef",
            "SK-LIVE-ABCDEF",
            "Bearer",
            "api_key",
            "my-secret",
            "authorization",
            "abcdefghijklmnopqrstuvwxyz012345",
            "a b",
            "prompt:draw a cat",
            "",
        ] {
            assert!(
                budget.record(DAY, 1_000, bad, "detail", 1).is_err(),
                "accepted the service name {bad:?}"
            );
            assert!(
                budget.record(DAY, 1_000, "upscale", bad, 1).is_err(),
                "accepted the model name {bad:?}"
            );
            assert!(budget.set_model_price(bad, 1.0).is_err());
        }
        let long = "a".repeat(MAX_NAME_LEN + 1);
        assert_eq!(
            budget.record(DAY, 1_000, &long, "detail", 1),
            Err(BudgetError::NameTooLong)
        );
        assert!(budget.history().is_empty());
        assert_eq!(budget.total_requests(), 0);
        assert_eq!(budget.session_total(), 0.0);
        assert!(budget.set_caps(Some(-1.0), None, 0.8).is_err());
        assert!(budget.set_caps(Some(1.0), None, 0.0).is_err());
        assert!(budget.set_caps(Some(1.0), None, 1.5).is_err());
        assert!(budget.set_model_price("detail", f64::NAN).is_err());
        assert!(budget.record(DAY, 1_000, "upscale", "detail", 0).is_err());
    }

    #[test]
    fn no_entry_ever_holds_a_key_or_prompt_text() {
        let mut budget = priced();
        record_ok(&mut budget, "upscale", "detail", 2);
        // A key and a prompt offered as names are refused, so they can
        // never reach an entry.
        assert!(budget
            .record(DAY, 2_000, "sk-live-0123456789abcdef", "detail", 1)
            .is_err());
        assert!(budget
            .record(DAY, 3_000, "upscale", "please draw a cat", 1)
            .is_err());
        let text = budget.to_json();
        assert!(!text.contains("sk-"));
        assert!(!text.contains("cat"));

        let value: Value = serde_json::from_str(&text).expect("the text this module wrote");
        let entries = value
            .get("history")
            .and_then(Value::as_array)
            .expect("the history array");
        assert_eq!(entries.len(), 1);
        for entry in entries {
            let map = entry.as_object().expect("an entry object");
            assert_eq!(map.len(), 5);
            for key in ["time_ms", "service", "model", "quantity", "cost"] {
                assert!(map.contains_key(key), "the entry lost {key}");
            }
        }
    }

    #[test]
    fn errors_explain_themselves_in_english() {
        let texts = [
            BudgetError::InvalidName,
            BudgetError::NameTooLong,
            BudgetError::SecretLike,
            BudgetError::InvalidQuantity,
            BudgetError::InvalidCap,
            BudgetError::InvalidRatio,
            BudgetError::InvalidPrice,
            BudgetError::TooManyServices,
            BudgetError::Malformed,
            BudgetError::UnsupportedVersion,
            BudgetError::TooLarge,
        ];
        for error in texts {
            let text = error.to_string();
            assert!(!text.is_empty());
            assert!(text.is_ascii(), "{text}");
        }
        assert_eq!(CapKind::Daily.name(), "daily");
        assert_eq!(CapKind::Session.name(), "session");
        assert_eq!(RequestBudget::day_key_of(MS_PER_DAY * 3 + 5), 3);
    }
}
