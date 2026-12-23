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
//! document, history or save state. The plan protocol comes with its own
//! steps (B03).

pub mod guard;
pub mod movement;
pub mod preview;
pub mod snapshot;
