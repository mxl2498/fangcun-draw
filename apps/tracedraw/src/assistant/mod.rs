//! The Fangcun Assistant's own modules.
//!
//! `snapshot` is the picture of what a plan acts on (A05): the drawing,
//! its revision, the page and the objects, with what was true about
//! them. `guard` is the target guard (A06): why a selected object cannot
//! be edited (empty selection, object or layer lock, hidden, read-only
//! source, group or clip-frame membership). `movement` is the exact move
//! form (A07): four directions and signed distances in mm through
//! `App::nudge`. `preview` is the isolated preview (A08): simulate the
//! move on a copy, switch before and after, never touching the original
//! document, history or save state. `batch` is the atomic plan executor
//! (A09) and its one-success-only, stale-refusing ledger (A10). `intent`
//! parses Chinese instructions and units (B01). `style` is the font-size
//! and solid-fill operations (B02). `protocol` is the plan protocol
//! validator (B03): strict JSON parsing, alias binding, scope checks and
//! conversion into executable batch steps. `provider` is the model
//! provider adapter (B04): connection settings, base URL rules, request
//! building for Chat Completions and Responses, reply parsing, status
//! classification, secret redaction and offline replay of recorded
//! answers. `outbound` is the outbound data control (B05): what may leave
//! the machine, the preview of every sent and omitted field, the send
//! gate and a log line without keys or values. `sequence` is the
//! multi-step instruction preview (B06): a sentence parsed into several
//! intents, simulated in order on an isolated copy with each step's
//! difference, then applied as one batch plan.

pub mod batch;
pub mod guard;
pub mod intent;
pub mod movement;
pub mod outbound;
pub mod preview;
pub mod protocol;
pub mod provider;
pub mod sequence;
pub mod snapshot;
pub mod style;
