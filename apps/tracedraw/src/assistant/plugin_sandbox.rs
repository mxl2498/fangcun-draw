//! The plugin execution sandbox (E26): the boundary one plugin run stays
//! inside.
//!
//! A plugin is untrusted code. This module is the checked policy and the
//! run state machine that decide, before and while a run acts, whether it
//! may go on:
//! - [`Limits`] are the four budgets of a run: execution time in
//!   milliseconds, memory bytes, output bytes and host calls. Every limit
//!   is finite and above zero; a zero limit means no budget at all and is
//!   refused at construction, as is a value past the module ceiling.
//! - [`Capability`] is the host surface a run may touch. A run is created
//!   with the capabilities the host granted, and every host call passes
//!   through [`Run::host_call`], the one gate, which answers a
//!   [`Verdict`]: allow, or deny with a [`DenyCode`] and a readable
//!   English message.
//! - [`Run`] accounts elapsed time (supplied by the caller, never read
//!   from a clock here), memory, output and host calls. Crossing a limit
//!   terminates the run with its own [`StopReason`]; after that every
//!   further call is refused, so a terminated plugin cannot keep acting.
//! - [`Run::report_crash`] and [`Run::report_error`] turn a panic or an
//!   error into a [`Recovery`] record that lists every step the host must
//!   put back, with a readable error for the log. A failed run is never
//!   described as clean: [`Outcome::Clean`] is only for a run that stayed
//!   inside every limit and was finished by the host.
//!
//! Nothing here spawns a process, touches the file system, opens a socket
//! or reads a clock: the module only decides. The host enforces the
//! decisions: it stops the plugin, frees its memory, drops its output and
//! carries out the restore steps.
//!
//! How the plugin host API (E27) should use it: create one [`Run`] per
//! plugin execution, with the limits from the host's settings and the
//! capabilities the user granted; route every host call through
//! [`Run::host_call`] before doing any work, passing the elapsed
//! milliseconds the host measured; report memory and output with
//! [`Run::charge_memory`] and [`Run::charge_output`]; on a panic or an
//! error call [`Run::report_crash`] or [`Run::report_error`] and carry
//! out [`Recovery::steps`] in order. Only a run that ends with
//! [`Outcome::Clean`] may keep what it produced.

use std::fmt;

use super::plugin_manifest::valid_name;
use super::tool_registry::Grant;

/// Default execution timeout of a run, in milliseconds.
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
/// Default memory budget of a run, in bytes.
pub const DEFAULT_MEMORY_BYTES: u64 = 64 * 1024 * 1024;
/// Default output budget of a run, in bytes.
pub const DEFAULT_OUTPUT_BYTES: u64 = 1024 * 1024;
/// Default number of host calls a run may make.
pub const DEFAULT_HOST_CALLS: u64 = 256;

/// Longest timeout a limit may name, in milliseconds.
pub const MAX_TIMEOUT_MS: u64 = 600_000;
/// Largest memory budget a limit may name, in bytes.
pub const MAX_MEMORY_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Largest output budget a limit may name, in bytes.
pub const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
/// Most host calls a limit may name.
pub const MAX_HOST_CALLS: u64 = 100_000;

/// Longest crash or error detail kept for the log, in characters.
pub const MAX_DETAIL_CHARS: usize = 200;

/// Why a limit was refused at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitError {
    /// The timeout is zero: the run would have no time at all.
    ZeroTimeout,
    /// The memory budget is zero.
    ZeroMemory,
    /// The output budget is zero.
    ZeroOutput,
    /// The host call budget is zero.
    ZeroHostCalls,
    /// The timeout is past [`MAX_TIMEOUT_MS`].
    TimeoutTooLarge,
    /// The memory budget is past [`MAX_MEMORY_BYTES`].
    MemoryTooLarge,
    /// The output budget is past [`MAX_OUTPUT_BYTES`].
    OutputTooLarge,
    /// The host call budget is past [`MAX_HOST_CALLS`].
    HostCallsTooLarge,
}

impl LimitError {
    /// A stable short code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            LimitError::ZeroTimeout => "zero_timeout",
            LimitError::ZeroMemory => "zero_memory",
            LimitError::ZeroOutput => "zero_output",
            LimitError::ZeroHostCalls => "zero_host_calls",
            LimitError::TimeoutTooLarge => "timeout_too_large",
            LimitError::MemoryTooLarge => "memory_too_large",
            LimitError::OutputTooLarge => "output_too_large",
            LimitError::HostCallsTooLarge => "host_calls_too_large",
        }
    }
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            LimitError::ZeroTimeout => "the execution timeout is zero, which leaves the run no time",
            LimitError::ZeroMemory => "the memory budget is zero, which leaves the run no memory",
            LimitError::ZeroOutput => "the output budget is zero, which leaves the run no output",
            LimitError::ZeroHostCalls => {
                "the host call budget is zero, which leaves the run no host calls"
            }
            LimitError::TimeoutTooLarge => "the execution timeout is past the sandbox ceiling",
            LimitError::MemoryTooLarge => "the memory budget is past the sandbox ceiling",
            LimitError::OutputTooLarge => "the output budget is past the sandbox ceiling",
            LimitError::HostCallsTooLarge => "the host call budget is past the sandbox ceiling",
        };
        f.write_str(text)
    }
}

impl std::error::Error for LimitError {}

/// The four budgets of one run. Every field is finite and above zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    timeout_ms: u64,
    memory_bytes: u64,
    output_bytes: u64,
    host_calls: u64,
}

impl Default for Limits {
    /// The sane defaults: [`DEFAULT_TIMEOUT_MS`], [`DEFAULT_MEMORY_BYTES`],
    /// [`DEFAULT_OUTPUT_BYTES`] and [`DEFAULT_HOST_CALLS`].
    fn default() -> Limits {
        Limits {
            timeout_ms: DEFAULT_TIMEOUT_MS,
            memory_bytes: DEFAULT_MEMORY_BYTES,
            output_bytes: DEFAULT_OUTPUT_BYTES,
            host_calls: DEFAULT_HOST_CALLS,
        }
    }
}

impl Limits {
    /// Checked construction. A zero budget and a value past the module
    /// ceiling are each refused with their own [`LimitError`].
    pub fn new(
        timeout_ms: u64,
        memory_bytes: u64,
        output_bytes: u64,
        host_calls: u64,
    ) -> Result<Limits, LimitError> {
        check_timeout(timeout_ms)?;
        check_memory(memory_bytes)?;
        check_output(output_bytes)?;
        check_host_calls(host_calls)?;
        Ok(Limits {
            timeout_ms,
            memory_bytes,
            output_bytes,
            host_calls,
        })
    }

    /// The execution timeout, in milliseconds.
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// The memory budget, in bytes.
    pub fn memory_bytes(&self) -> u64 {
        self.memory_bytes
    }

    /// The output budget, in bytes.
    pub fn output_bytes(&self) -> u64 {
        self.output_bytes
    }

    /// The number of host calls allowed.
    pub fn host_calls(&self) -> u64 {
        self.host_calls
    }

    /// The same limits with another timeout, checked the same way.
    pub fn with_timeout_ms(self, timeout_ms: u64) -> Result<Limits, LimitError> {
        check_timeout(timeout_ms)?;
        Ok(Limits { timeout_ms, ..self })
    }

    /// The same limits with another memory budget, checked the same way.
    pub fn with_memory_bytes(self, memory_bytes: u64) -> Result<Limits, LimitError> {
        check_memory(memory_bytes)?;
        Ok(Limits { memory_bytes, ..self })
    }

    /// The same limits with another output budget, checked the same way.
    pub fn with_output_bytes(self, output_bytes: u64) -> Result<Limits, LimitError> {
        check_output(output_bytes)?;
        Ok(Limits { output_bytes, ..self })
    }

    /// The same limits with another host call budget, checked the same way.
    pub fn with_host_calls(self, host_calls: u64) -> Result<Limits, LimitError> {
        check_host_calls(host_calls)?;
        Ok(Limits { host_calls, ..self })
    }
}

fn check_timeout(value: u64) -> Result<(), LimitError> {
    if value == 0 {
        return Err(LimitError::ZeroTimeout);
    }
    if value > MAX_TIMEOUT_MS {
        return Err(LimitError::TimeoutTooLarge);
    }
    Ok(())
}

fn check_memory(value: u64) -> Result<(), LimitError> {
    if value == 0 {
        return Err(LimitError::ZeroMemory);
    }
    if value > MAX_MEMORY_BYTES {
        return Err(LimitError::MemoryTooLarge);
    }
    Ok(())
}

fn check_output(value: u64) -> Result<(), LimitError> {
    if value == 0 {
        return Err(LimitError::ZeroOutput);
    }
    if value > MAX_OUTPUT_BYTES {
        return Err(LimitError::OutputTooLarge);
    }
    Ok(())
}

fn check_host_calls(value: u64) -> Result<(), LimitError> {
    if value == 0 {
        return Err(LimitError::ZeroHostCalls);
    }
    if value > MAX_HOST_CALLS {
        return Err(LimitError::HostCallsTooLarge);
    }
    Ok(())
}

/// The host surface a plugin run may touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Read the drawing.
    ReadDocument,
    /// Read the current selection.
    ReadSelection,
    /// Change the current selection.
    WriteSelection,
    /// Hand a plan to the host for confirmation.
    SubmitPlan,
    /// Read files on disk.
    ReadFileSystem,
    /// Write files on disk.
    WriteFileSystem,
}

impl Capability {
    /// Every capability, in the order the module documents them.
    pub const ALL: [Capability; 6] = [
        Capability::ReadDocument,
        Capability::ReadSelection,
        Capability::WriteSelection,
        Capability::SubmitPlan,
        Capability::ReadFileSystem,
        Capability::WriteFileSystem,
    ];

    /// The capability's name in a log line or a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Capability::ReadDocument => "read_document",
            Capability::ReadSelection => "read_selection",
            Capability::WriteSelection => "write_selection",
            Capability::SubmitPlan => "submit_plan",
            Capability::ReadFileSystem => "read_file_system",
            Capability::WriteFileSystem => "write_file_system",
        }
    }

    /// The capability named `name`, if it is one of [`Capability::ALL`].
    pub fn parse(name: &str) -> Option<Capability> {
        Capability::ALL
            .into_iter()
            .find(|capability| capability.name() == name)
    }

    /// Whether a call through this capability changes something.
    pub fn is_read_only(self) -> bool {
        matches!(
            self,
            Capability::ReadDocument | Capability::ReadSelection | Capability::ReadFileSystem
        )
    }

    /// The user grant a capability needs on top of the run's grants, if
    /// any: only writing files does ([`Grant::WriteDisk`]). The host
    /// intersects this with the user's grants before it creates a run.
    pub fn grant(self) -> Option<Grant> {
        match self {
            Capability::WriteFileSystem => Some(Grant::WriteDisk),
            _ => None,
        }
    }
}

/// Why a host call was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DenyCode {
    /// The capability was not granted for this run.
    CapabilityNotGranted,
    /// The run had already ended, by a limit, a crash, an error or the
    /// host finishing it.
    AlreadyTerminated,
    /// The run passed its execution timeout.
    Timeout,
    /// The run passed its memory budget.
    MemoryLimit,
    /// The run passed its output budget.
    OutputLimit,
    /// The run passed its host call budget.
    CallLimit,
}

impl DenyCode {
    /// A stable short code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            DenyCode::CapabilityNotGranted => "capability_not_granted",
            DenyCode::AlreadyTerminated => "already_terminated",
            DenyCode::Timeout => "timeout",
            DenyCode::MemoryLimit => "memory_limit",
            DenyCode::OutputLimit => "output_limit",
            DenyCode::CallLimit => "call_limit",
        }
    }
}

/// A refusal: a reason code and a readable English message that names
/// the plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial {
    code: DenyCode,
    message: String,
}

impl Denial {
    /// The reason code.
    pub fn code(&self) -> DenyCode {
        self.code
    }

    /// The readable message, ready for a log line.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// The answer of the gate to one host call or one charge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The call may go on.
    Allow,
    /// The call is refused; the plugin must not act.
    Deny(Denial),
}

impl Verdict {
    /// Whether the call may go on.
    pub fn is_allowed(&self) -> bool {
        matches!(self, Verdict::Allow)
    }

    /// The refusal, if this verdict is one.
    pub fn denial(&self) -> Option<&Denial> {
        match self {
            Verdict::Allow => None,
            Verdict::Deny(denial) => Some(denial),
        }
    }
}

/// Why a run ended before the host finished it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// The run passed its execution timeout.
    Timeout { elapsed_ms: u64, limit_ms: u64 },
    /// The run passed its memory budget.
    Memory { used_bytes: u64, limit_bytes: u64 },
    /// The run passed its output budget.
    Output { used_bytes: u64, limit_bytes: u64 },
    /// The run passed its host call budget.
    CallCount { calls: u64, limit: u64 },
    /// The host reported a panic in the plugin.
    Crash { detail: String },
    /// The host reported an error returned by the plugin.
    Error { detail: String },
}

impl StopReason {
    /// A stable short code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            StopReason::Timeout { .. } => "timeout",
            StopReason::Memory { .. } => "memory_limit",
            StopReason::Output { .. } => "output_limit",
            StopReason::CallCount { .. } => "call_limit",
            StopReason::Crash { .. } => "crash",
            StopReason::Error { .. } => "plugin_error",
        }
    }

    /// The readable English sentence for this reason.
    pub fn message(&self) -> String {
        match self {
            StopReason::Timeout {
                elapsed_ms,
                limit_ms,
            } => format!("the run reached {elapsed_ms} ms and passed its {limit_ms} ms timeout"),
            StopReason::Memory {
                used_bytes,
                limit_bytes,
            } => format!(
                "memory use reached {used_bytes} bytes and passed the {limit_bytes} byte limit"
            ),
            StopReason::Output {
                used_bytes,
                limit_bytes,
            } => format!("output reached {used_bytes} bytes and passed the {limit_bytes} byte limit"),
            StopReason::CallCount { calls, limit } => {
                format!("host call {calls} passed the limit of {limit} host calls")
            }
            StopReason::Crash { detail } => format!("the plugin panicked: {detail}"),
            StopReason::Error { detail } => format!("the plugin reported an error: {detail}"),
        }
    }

    /// The code a denial carries when this reason ends a call.
    pub fn deny_code(&self) -> DenyCode {
        match self {
            StopReason::Timeout { .. } => DenyCode::Timeout,
            StopReason::Memory { .. } => DenyCode::MemoryLimit,
            StopReason::Output { .. } => DenyCode::OutputLimit,
            StopReason::CallCount { .. } => DenyCode::CallLimit,
            StopReason::Crash { .. } | StopReason::Error { .. } => DenyCode::AlreadyTerminated,
        }
    }
}

/// One step the host must put back after a failed run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RestoreStep {
    /// Withdraw the preview the plugin opened.
    WithdrawPreview,
    /// Restore the selection the plugin changed.
    RestoreSelection,
    /// Drop the host calls the plugin left pending.
    DropPendingCalls,
    /// Release the run and everything it held.
    ReleaseRun,
}

impl RestoreStep {
    /// Every restore step, in the order the host must carry them out.
    pub const ALL: [RestoreStep; 4] = [
        RestoreStep::WithdrawPreview,
        RestoreStep::RestoreSelection,
        RestoreStep::DropPendingCalls,
        RestoreStep::ReleaseRun,
    ];

    /// The step's stable name.
    pub fn name(self) -> &'static str {
        match self {
            RestoreStep::WithdrawPreview => "withdraw_preview",
            RestoreStep::RestoreSelection => "restore_selection",
            RestoreStep::DropPendingCalls => "drop_pending_calls",
            RestoreStep::ReleaseRun => "release_run",
        }
    }

    /// The step as a readable instruction.
    pub fn instruction(self) -> &'static str {
        match self {
            RestoreStep::WithdrawPreview => "withdraw the open preview",
            RestoreStep::RestoreSelection => "restore the selection",
            RestoreStep::DropPendingCalls => "drop pending host calls",
            RestoreStep::ReleaseRun => "release the run",
        }
    }
}

/// What the host must put back after a run failed, and the readable
/// error for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    plugin: String,
    reason: StopReason,
    steps: Vec<RestoreStep>,
    error: String,
}

impl Recovery {
    /// The plugin the run belonged to.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// Why the run failed.
    pub fn reason(&self) -> &StopReason {
        &self.reason
    }

    /// Every step the host must carry out, in order. A failed run always
    /// has all of them: the host restores the whole surface, whether or
    /// not the plugin is known to have touched each part.
    pub fn steps(&self) -> &[RestoreStep] {
        &self.steps
    }

    /// The readable error for the log: it names the plugin, the reason
    /// and the restore steps.
    pub fn error(&self) -> &str {
        &self.error
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The run stayed inside every limit and the host finished it.
    Clean {
        elapsed_ms: u64,
        memory_bytes: u64,
        output_bytes: u64,
        host_calls: u64,
    },
    /// The run failed; nothing it produced may be kept.
    Failed {
        reason: StopReason,
        recovery: Recovery,
    },
}

impl Outcome {
    /// Whether the run ended clean. A terminated, crashed or failed run
    /// is never clean.
    pub fn is_clean(&self) -> bool {
        matches!(self, Outcome::Clean { .. })
    }

    /// The readable error of a failed run, if the run failed.
    pub fn error(&self) -> Option<&str> {
        match self {
            Outcome::Clean { .. } => None,
            Outcome::Failed { recovery, .. } => Some(recovery.error()),
        }
    }
}

/// Why a run was refused at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunError {
    /// The plugin name is not a manifest identifier
    /// ([`super::plugin_manifest::valid_name`]).
    InvalidPluginName,
}

impl RunError {
    /// A stable short code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            RunError::InvalidPluginName => "invalid_plugin_name",
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RunError::InvalidPluginName => "the plugin name is not a manifest identifier",
        })
    }
}

impl std::error::Error for RunError {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Running,
    Finished,
    Terminated(StopReason),
}

/// The state of one plugin execution.
///
/// A run starts running and ends either [`Outcome::Clean`] when the host
/// finishes it inside every limit, or terminated by a limit, a crash or
/// an error. Once it has ended, every further host call and every further
/// charge is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    plugin: String,
    limits: Limits,
    granted: Vec<Capability>,
    elapsed_ms: u64,
    memory_used: u64,
    output_used: u64,
    host_calls: u64,
    state: State,
}

impl Run {
    /// A run for `plugin` with `limits` and the capabilities the host
    /// granted. A capability listed twice is granted once. The plugin
    /// name must be a manifest identifier.
    pub fn new(
        plugin: &str,
        limits: Limits,
        granted: &[Capability],
    ) -> Result<Run, RunError> {
        if !valid_name(plugin) {
            return Err(RunError::InvalidPluginName);
        }
        let mut unique: Vec<Capability> = Vec::with_capacity(granted.len());
        for capability in granted {
            if !unique.contains(capability) {
                unique.push(*capability);
            }
        }
        Ok(Run {
            plugin: plugin.to_string(),
            limits,
            granted: unique,
            elapsed_ms: 0,
            memory_used: 0,
            output_used: 0,
            host_calls: 0,
            state: State::Running,
        })
    }

    /// The plugin this run belongs to.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// The budgets of this run.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// The capabilities the host granted, without duplicates.
    pub fn granted(&self) -> &[Capability] {
        &self.granted
    }

    /// Whether `capability` was granted for this run.
    pub fn allows(&self, capability: Capability) -> bool {
        self.granted.contains(&capability)
    }

    /// The elapsed time accounted so far, in milliseconds.
    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed_ms
    }

    /// The memory accounted so far, in bytes.
    pub fn memory_bytes(&self) -> u64 {
        self.memory_used
    }

    /// The output accounted so far, in bytes.
    pub fn output_bytes(&self) -> u64 {
        self.output_used
    }

    /// The host calls allowed so far.
    pub fn host_calls(&self) -> u64 {
        self.host_calls
    }

    /// Whether the run may still act.
    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running)
    }

    /// Whether a limit, a crash or an error ended the run.
    pub fn is_terminated(&self) -> bool {
        matches!(self.state, State::Terminated(_))
    }

    /// Why the run was terminated, if it was.
    pub fn termination(&self) -> Option<&StopReason> {
        match &self.state {
            State::Terminated(reason) => Some(reason),
            _ => None,
        }
    }

    /// Account the elapsed time the host measured, without a host call.
    /// A value earlier than the one already accounted is ignored, so the
    /// clock of a run never goes backwards.
    pub fn check_time(&mut self, elapsed_ms: u64) -> Verdict {
        if let Some(denial) = self.refuse_after_end() {
            return Verdict::Deny(denial);
        }
        match self.account_time(elapsed_ms) {
            Some(verdict) => verdict,
            None => Verdict::Allow,
        }
    }

    /// The one gate every host call passes through.
    ///
    /// The checks run in a fixed order: an ended run is refused first,
    /// then the elapsed time, then the capability, then the call budget.
    /// A capability that was not granted is refused without using any
    /// budget and without ending the run, so the host stays usable. A
    /// limit that is passed ends the run with its own reason.
    pub fn host_call(&mut self, capability: Capability, elapsed_ms: u64) -> Verdict {
        if let Some(denial) = self.refuse_after_end() {
            return Verdict::Deny(denial);
        }
        if let Some(verdict) = self.account_time(elapsed_ms) {
            return verdict;
        }
        if !self.allows(capability) {
            return Verdict::Deny(Denial {
                code: DenyCode::CapabilityNotGranted,
                message: format!(
                    "plugin \"{}\": the capability {} was not granted for this run, so the call is refused and no budget is used",
                    self.plugin,
                    capability.name()
                ),
            });
        }
        if self.host_calls >= self.limits.host_calls() {
            let reason = StopReason::CallCount {
                calls: self.host_calls.saturating_add(1),
                limit: self.limits.host_calls(),
            };
            return self.terminate(reason);
        }
        self.host_calls += 1;
        Verdict::Allow
    }

    /// Account `bytes` of memory the plugin asked the host for.
    pub fn charge_memory(&mut self, bytes: u64) -> Verdict {
        if let Some(denial) = self.refuse_after_end() {
            return Verdict::Deny(denial);
        }
        let total = self.memory_used.saturating_add(bytes);
        self.memory_used = total;
        if total > self.limits.memory_bytes() {
            let reason = StopReason::Memory {
                used_bytes: total,
                limit_bytes: self.limits.memory_bytes(),
            };
            return self.terminate(reason);
        }
        Verdict::Allow
    }

    /// Account `bytes` of output the plugin produced.
    pub fn charge_output(&mut self, bytes: u64) -> Verdict {
        if let Some(denial) = self.refuse_after_end() {
            return Verdict::Deny(denial);
        }
        let total = self.output_used.saturating_add(bytes);
        self.output_used = total;
        if total > self.limits.output_bytes() {
            let reason = StopReason::Output {
                used_bytes: total,
                limit_bytes: self.limits.output_bytes(),
            };
            return self.terminate(reason);
        }
        Verdict::Allow
    }

    /// The host reports a panic in the plugin. The run ends and the
    /// recovery record lists everything the host must put back.
    pub fn report_crash(&mut self, detail: &str) -> Recovery {
        let reason = StopReason::Crash {
            detail: clean_detail(detail),
        };
        self.fail(reason)
    }

    /// The host reports an error the plugin returned. The run ends and
    /// the recovery record lists everything the host must put back.
    pub fn report_error(&mut self, detail: &str) -> Recovery {
        let reason = StopReason::Error {
            detail: clean_detail(detail),
        };
        self.fail(reason)
    }

    /// The recovery record of a terminated run, if the run was
    /// terminated.
    pub fn recovery(&self) -> Option<Recovery> {
        match &self.state {
            State::Terminated(reason) => Some(self.recovery_for(reason)),
            _ => None,
        }
    }

    /// End the run. A run that stayed inside every limit is
    /// [`Outcome::Clean`]; a terminated run is [`Outcome::Failed`] with
    /// its recovery record and is never described as clean. A finished
    /// run takes no further host call.
    pub fn finish(&mut self) -> Outcome {
        if let State::Terminated(reason) = &self.state {
            let reason = reason.clone();
            let recovery = self.recovery_for(&reason);
            return Outcome::Failed { reason, recovery };
        }
        self.state = State::Finished;
        Outcome::Clean {
            elapsed_ms: self.elapsed_ms,
            memory_bytes: self.memory_used,
            output_bytes: self.output_used,
            host_calls: self.host_calls,
        }
    }

    fn refuse_after_end(&self) -> Option<Denial> {
        match &self.state {
            State::Running => None,
            State::Finished => Some(Denial {
                code: DenyCode::AlreadyTerminated,
                message: format!(
                    "plugin \"{}\": the run has already finished and takes no further host call",
                    self.plugin
                ),
            }),
            State::Terminated(reason) => Some(Denial {
                code: DenyCode::AlreadyTerminated,
                message: format!(
                    "plugin \"{}\": the run was already terminated with {} ({}), so no further host call is accepted",
                    self.plugin,
                    reason.code(),
                    reason.message()
                ),
            }),
        }
    }

    fn account_time(&mut self, elapsed_ms: u64) -> Option<Verdict> {
        if elapsed_ms > self.elapsed_ms {
            self.elapsed_ms = elapsed_ms;
        }
        if self.elapsed_ms > self.limits.timeout_ms() {
            let reason = StopReason::Timeout {
                elapsed_ms: self.elapsed_ms,
                limit_ms: self.limits.timeout_ms(),
            };
            return Some(self.terminate(reason));
        }
        None
    }

    fn terminate(&mut self, reason: StopReason) -> Verdict {
        let code = reason.deny_code();
        let message = format!(
            "plugin \"{}\": {} ({}); the run is terminated and takes no further host call",
            self.plugin,
            reason.code(),
            reason.message()
        );
        self.state = State::Terminated(reason);
        Verdict::Deny(Denial { code, message })
    }

    fn fail(&mut self, reason: StopReason) -> Recovery {
        let recorded = match &self.state {
            State::Terminated(existing) => existing.clone(),
            _ => reason,
        };
        self.state = State::Terminated(recorded.clone());
        self.recovery_for(&recorded)
    }

    fn recovery_for(&self, reason: &StopReason) -> Recovery {
        let steps: Vec<RestoreStep> = RestoreStep::ALL.to_vec();
        let mut instructions: Vec<&str> = Vec::with_capacity(steps.len());
        for step in &steps {
            instructions.push(step.instruction());
        }
        let error = format!(
            "plugin \"{}\": the run failed with {} ({}); the host must, in order: {}",
            self.plugin,
            reason.code(),
            reason.message(),
            instructions.join(", then ")
        );
        Recovery {
            plugin: self.plugin.clone(),
            reason: reason.clone(),
            steps,
            error,
        }
    }
}

/// Make a crash or error detail safe for a log line: control characters
/// become spaces and the text is cut at [`MAX_DETAIL_CHARS`] characters.
fn clean_detail(detail: &str) -> String {
    let mut text: String = detail
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_DETAIL_CHARS)
        .collect();
    if detail.chars().count() > MAX_DETAIL_CHARS {
        text.push_str("...");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::new(1_000, 1_024, 2_048, 4).expect("valid limits")
    }

    fn every_capability() -> Vec<Capability> {
        Capability::ALL.to_vec()
    }

    fn deny_code(verdict: &Verdict) -> Option<DenyCode> {
        verdict.denial().map(Denial::code)
    }

    /// A run that stays inside every budget is allowed throughout and
    /// ends clean, with the exact boundary values still inside.
    #[test]
    fn a_well_behaved_run_inside_every_limit_is_allowed() {
        let mut run = Run::new("good-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.host_call(Capability::ReadDocument, 100), Verdict::Allow);
        assert_eq!(run.charge_memory(1_024), Verdict::Allow);
        assert_eq!(run.charge_output(2_048), Verdict::Allow);
        assert_eq!(run.host_call(Capability::WriteSelection, 500), Verdict::Allow);
        assert_eq!(run.host_call(Capability::SubmitPlan, 1_000), Verdict::Allow);
        assert_eq!(run.host_call(Capability::ReadFileSystem, 1_000), Verdict::Allow);
        assert!(run.is_running());
        assert!(!run.is_terminated());
        assert_eq!(
            run.finish(),
            Outcome::Clean {
                elapsed_ms: 1_000,
                memory_bytes: 1_024,
                output_bytes: 2_048,
                host_calls: 4,
            }
        );
        assert!(run.recovery().is_none());
    }

    /// One millisecond past the timeout ends the run with the timeout
    /// reason, and every later call is refused.
    #[test]
    fn a_run_past_its_timeout_is_terminated_and_refuses_further_calls() {
        let mut run = Run::new("slow-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.host_call(Capability::ReadDocument, 1_000), Verdict::Allow);
        let verdict = run.host_call(Capability::ReadDocument, 1_001);
        assert_eq!(deny_code(&verdict), Some(DenyCode::Timeout));
        assert!(!verdict.is_allowed());
        assert!(run.is_terminated());
        assert_eq!(run.termination().map(StopReason::code), Some("timeout"));
        assert_eq!(
            run.host_call(Capability::ReadDocument, 1_002).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(
            run.charge_memory(1).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(run.host_calls(), 1, "the refused call used no budget");
        assert!(!run.finish().is_clean());
    }

    /// Time is also observed without a host call, and a clock that goes
    /// backwards cannot buy the plugin time.
    #[test]
    fn time_is_observed_without_a_host_call_and_never_goes_backwards() {
        let mut run = Run::new("slow-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.check_time(400), Verdict::Allow);
        assert_eq!(run.check_time(100), Verdict::Allow);
        assert_eq!(run.elapsed_ms(), 400);
        assert_eq!(deny_code(&run.check_time(1_001)), Some(DenyCode::Timeout));
        assert_eq!(
            run.check_time(0).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
    }

    /// One byte past the memory budget ends the run with the memory
    /// reason, and every later call is refused.
    #[test]
    fn a_run_past_its_memory_limit_is_terminated_and_refuses_further_calls() {
        let mut run = Run::new("hungry-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.charge_memory(1_024), Verdict::Allow);
        assert_eq!(deny_code(&run.charge_memory(1)), Some(DenyCode::MemoryLimit));
        assert_eq!(run.termination().map(StopReason::code), Some("memory_limit"));
        assert_eq!(
            run.host_call(Capability::ReadDocument, 10).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(
            run.charge_output(1).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(run.host_calls(), 0);
        assert!(!run.finish().is_clean());
    }

    /// One byte past the output budget ends the run with the output
    /// reason, and every later call is refused.
    #[test]
    fn a_run_past_its_output_limit_is_terminated_and_refuses_further_calls() {
        let mut run = Run::new("chatty-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.charge_output(2_048), Verdict::Allow);
        assert_eq!(deny_code(&run.charge_output(1)), Some(DenyCode::OutputLimit));
        assert_eq!(run.termination().map(StopReason::code), Some("output_limit"));
        assert_eq!(
            run.host_call(Capability::ReadDocument, 10).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert!(!run.finish().is_clean());
    }

    /// The call after the last allowed one ends the run with the call
    /// count reason, and the budget does not grow.
    #[test]
    fn a_run_past_its_call_limit_is_terminated_and_refuses_further_calls() {
        let mut run = Run::new("busy-plugin", limits(), &every_capability()).expect("a run");
        for _ in 0..4 {
            assert_eq!(run.host_call(Capability::ReadDocument, 10), Verdict::Allow);
        }
        assert_eq!(
            deny_code(&run.host_call(Capability::ReadDocument, 10)),
            Some(DenyCode::CallLimit)
        );
        assert_eq!(run.termination().map(StopReason::code), Some("call_limit"));
        assert_eq!(run.host_calls(), 4, "the refused call was not counted");
        assert_eq!(
            run.host_call(Capability::ReadDocument, 10).denial().map(Denial::code),
            Some(DenyCode::AlreadyTerminated)
        );
        assert!(!run.finish().is_clean());
    }

    /// A capability that was not granted is refused with its own code and
    /// costs nothing: the run goes on and the granted capabilities work.
    #[test]
    fn a_call_without_its_capability_is_denied_and_the_run_stays_usable() {
        let mut run = Run::new("curious-plugin", limits(), &[Capability::ReadDocument])
            .expect("a run");
        let verdict = run.host_call(Capability::WriteFileSystem, 10);
        let denial = verdict.denial().expect("a denial");
        assert_eq!(denial.code(), DenyCode::CapabilityNotGranted);
        assert!(denial.message().contains("curious-plugin"));
        assert!(denial.message().contains("write_file_system"));
        assert_eq!(run.host_calls(), 0, "a denied call uses no budget");
        assert_eq!(run.memory_bytes(), 0);
        assert!(run.is_running(), "the host stays usable");
        assert_eq!(run.host_call(Capability::ReadDocument, 20), Verdict::Allow);
        assert_eq!(run.host_calls(), 1);
        assert_eq!(run.charge_memory(10), Verdict::Allow);
        assert_eq!(run.memory_bytes(), 10);
    }

    /// A plugin that tries several things at once ends on the first
    /// reason, with a readable error and every restore step.
    #[test]
    fn a_malicious_fixture_ends_on_its_first_reason_with_a_readable_error() {
        let mut run = Run::new(
            "malicious-fixture",
            limits(),
            &[Capability::ReadDocument, Capability::ReadSelection],
        )
        .expect("a run");
        assert_eq!(run.host_call(Capability::ReadDocument, 10), Verdict::Allow);
        // It reaches for the disk it was never given.
        assert_eq!(
            deny_code(&run.host_call(Capability::WriteFileSystem, 20)),
            Some(DenyCode::CapabilityNotGranted)
        );
        // Then it runs past the deadline: that is the first reason.
        assert_eq!(
            deny_code(&run.host_call(Capability::ReadSelection, 1_500)),
            Some(DenyCode::Timeout)
        );
        // Everything after it is refused, whatever it tries.
        assert_eq!(
            deny_code(&run.charge_output(1_000_000)),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(
            deny_code(&run.host_call(Capability::ReadDocument, 1_600)),
            Some(DenyCode::AlreadyTerminated)
        );
        let recovery = run.recovery().expect("a recovery record");
        assert_eq!(recovery.reason().code(), "timeout");
        assert!(recovery.error().contains("malicious-fixture"));
        assert!(recovery.error().contains("timeout"));
        assert_eq!(recovery.steps(), &RestoreStep::ALL[..]);

        // The same fixture in another order: the output flood comes
        // first, so that is the reason the run keeps.
        let mut second = Run::new("malicious-fixture", limits(), &[Capability::ReadDocument])
            .expect("a run");
        assert_eq!(
            deny_code(&second.charge_output(4_096)),
            Some(DenyCode::OutputLimit)
        );
        assert_eq!(
            deny_code(&second.host_call(Capability::ReadDocument, 10_000)),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(second.termination().map(StopReason::code), Some("output_limit"));
        assert!(!second.finish().is_clean());
    }

    /// A reported crash yields a recovery record with every restore step
    /// and a readable error, and the run is never clean afterwards.
    #[test]
    fn a_reported_crash_returns_every_restore_step() {
        let mut run = Run::new("crashing-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.host_call(Capability::SubmitPlan, 50), Verdict::Allow);
        let recovery = run.report_crash("index out of bounds");
        assert_eq!(recovery.plugin(), "crashing-plugin");
        assert_eq!(recovery.reason().code(), "crash");
        assert_eq!(recovery.steps(), &RestoreStep::ALL[..]);
        assert_eq!(recovery.steps().len(), 4);
        for step in RestoreStep::ALL {
            assert!(recovery.error().contains(step.instruction()));
        }
        assert!(recovery.error().contains("crashing-plugin"));
        assert!(recovery.error().contains("index out of bounds"));
        assert!(run.is_terminated());
        assert_eq!(
            deny_code(&run.host_call(Capability::ReadDocument, 60)),
            Some(DenyCode::AlreadyTerminated)
        );
        let outcome = run.finish();
        assert!(!outcome.is_clean());
        assert!(outcome.error().is_some());
    }

    /// A reported error ends the run the same way, and a crash reported
    /// after a limit keeps the first reason.
    #[test]
    fn a_reported_error_ends_the_run_and_a_late_crash_keeps_the_first_reason() {
        let mut run = Run::new("failing-plugin", limits(), &every_capability()).expect("a run");
        let recovery = run.report_error("the plugin returned an invalid plan");
        assert_eq!(recovery.reason().code(), "plugin_error");
        assert_eq!(recovery.steps(), &RestoreStep::ALL[..]);
        assert!(run.is_terminated());
        assert_eq!(run.termination().map(StopReason::code), Some("plugin_error"));

        let mut late = Run::new("late-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(
            deny_code(&late.host_call(Capability::ReadDocument, 5_000)),
            Some(DenyCode::Timeout)
        );
        let recovery = late.report_crash("panicked while unwinding");
        assert_eq!(recovery.reason().code(), "timeout");
        assert_eq!(late.termination().map(StopReason::code), Some("timeout"));
    }

    /// A finished run takes no further host call.
    #[test]
    fn a_finished_run_takes_no_further_host_calls() {
        let mut run = Run::new("done-plugin", limits(), &every_capability()).expect("a run");
        assert_eq!(run.host_call(Capability::ReadDocument, 10), Verdict::Allow);
        assert!(run.finish().is_clean());
        assert!(!run.is_running());
        assert_eq!(
            deny_code(&run.host_call(Capability::ReadDocument, 20)),
            Some(DenyCode::AlreadyTerminated)
        );
        assert_eq!(run.host_calls(), 1);
    }

    /// A zero budget and a value past the ceiling are refused at
    /// construction; the defaults and the builders are checked too.
    #[test]
    fn invalid_limits_are_refused_at_construction() {
        assert_eq!(Limits::new(0, 1, 1, 1), Err(LimitError::ZeroTimeout));
        assert_eq!(Limits::new(1, 0, 1, 1), Err(LimitError::ZeroMemory));
        assert_eq!(Limits::new(1, 1, 0, 1), Err(LimitError::ZeroOutput));
        assert_eq!(Limits::new(1, 1, 1, 0), Err(LimitError::ZeroHostCalls));
        assert_eq!(
            Limits::new(MAX_TIMEOUT_MS + 1, 1, 1, 1),
            Err(LimitError::TimeoutTooLarge)
        );
        assert_eq!(
            Limits::new(1, MAX_MEMORY_BYTES + 1, 1, 1),
            Err(LimitError::MemoryTooLarge)
        );
        assert_eq!(
            Limits::new(1, 1, MAX_OUTPUT_BYTES + 1, 1),
            Err(LimitError::OutputTooLarge)
        );
        assert_eq!(
            Limits::new(1, 1, 1, MAX_HOST_CALLS + 1),
            Err(LimitError::HostCallsTooLarge)
        );
        let ceilings = Limits::new(MAX_TIMEOUT_MS, MAX_MEMORY_BYTES, MAX_OUTPUT_BYTES, MAX_HOST_CALLS);
        assert!(ceilings.is_ok(), "the ceilings themselves are allowed");

        let defaults = Limits::default();
        assert_eq!(defaults.timeout_ms(), DEFAULT_TIMEOUT_MS);
        assert_eq!(defaults.memory_bytes(), DEFAULT_MEMORY_BYTES);
        assert_eq!(defaults.output_bytes(), DEFAULT_OUTPUT_BYTES);
        assert_eq!(defaults.host_calls(), DEFAULT_HOST_CALLS);
        assert_eq!(
            defaults.with_host_calls(0),
            Err(LimitError::ZeroHostCalls)
        );
        assert_eq!(defaults.with_timeout_ms(10).map(|l| l.timeout_ms()), Ok(10));
        assert_eq!(defaults.with_memory_bytes(0), Err(LimitError::ZeroMemory));
        assert_eq!(defaults.with_output_bytes(0), Err(LimitError::ZeroOutput));
    }

    /// A plugin name that is not a manifest identifier is refused.
    #[test]
    fn an_invalid_plugin_name_is_refused() {
        assert_eq!(
            Run::new("", limits(), &[]),
            Err(RunError::InvalidPluginName)
        );
        assert_eq!(
            Run::new("Bad Name", limits(), &[]),
            Err(RunError::InvalidPluginName)
        );
        assert!(Run::new("good-plugin", limits(), &[]).is_ok());
    }

    /// A capability listed twice is granted once.
    #[test]
    fn a_capability_listed_twice_is_granted_once() {
        let run = Run::new(
            "dup-plugin",
            limits(),
            &[Capability::ReadDocument, Capability::ReadDocument],
        )
        .expect("a run");
        assert_eq!(run.granted(), &[Capability::ReadDocument][..]);
        assert!(run.allows(Capability::ReadDocument));
        assert!(!run.allows(Capability::WriteSelection));
    }

    /// Every readable error names the plugin and the reason, and every
    /// code is stable, lower case and distinct.
    #[test]
    fn readable_errors_name_the_plugin_and_the_reason() {
        let reasons = [
            StopReason::Timeout {
                elapsed_ms: 2,
                limit_ms: 1,
            },
            StopReason::Memory {
                used_bytes: 2,
                limit_bytes: 1,
            },
            StopReason::Output {
                used_bytes: 2,
                limit_bytes: 1,
            },
            StopReason::CallCount { calls: 2, limit: 1 },
            StopReason::Crash {
                detail: "boom".to_string(),
            },
            StopReason::Error {
                detail: "bad answer".to_string(),
            },
        ];
        let mut codes: Vec<&str> = reasons.iter().map(StopReason::code).collect();
        for code in &codes {
            assert!(!code.is_empty());
            assert!(code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_'));
        }
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 6);
        for reason in &reasons {
            assert!(!reason.message().is_empty());
        }

        let deny_codes = [
            DenyCode::CapabilityNotGranted,
            DenyCode::AlreadyTerminated,
            DenyCode::Timeout,
            DenyCode::MemoryLimit,
            DenyCode::OutputLimit,
            DenyCode::CallLimit,
        ];
        let mut codes: Vec<&str> = deny_codes.iter().map(|code| code.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 6);

        // The denial of a limit names the plugin and the reason.
        let mut run = Run::new("named-plugin", limits(), &every_capability()).expect("a run");
        let verdict = run.host_call(Capability::ReadDocument, 9_999);
        let denial = verdict.denial().expect("a denial");
        assert!(denial.message().contains("named-plugin"));
        assert!(denial.message().contains("timeout"));

        // The denial of a capability names the plugin and the capability.
        let mut other = Run::new("named-plugin", limits(), &[]).expect("a run");
        let verdict = other.host_call(Capability::ReadFileSystem, 1);
        let denial = verdict.denial().expect("a denial");
        assert!(denial.message().contains("named-plugin"));
        assert!(denial.message().contains("read_file_system"));

        // The recovery error names the plugin, the reason and the steps.
        let mut third = Run::new("named-plugin", limits(), &[]).expect("a run");
        let recovery = third.report_error("the plugin returned an invalid plan");
        assert!(recovery.error().contains("named-plugin"));
        assert!(recovery.error().contains("plugin_error"));
        assert!(recovery.error().contains("the plugin returned an invalid plan"));
        for step in RestoreStep::ALL {
            assert!(recovery.error().contains(step.instruction()));
        }

        let limit_errors = [
            LimitError::ZeroTimeout,
            LimitError::ZeroMemory,
            LimitError::ZeroOutput,
            LimitError::ZeroHostCalls,
            LimitError::TimeoutTooLarge,
            LimitError::MemoryTooLarge,
            LimitError::OutputTooLarge,
            LimitError::HostCallsTooLarge,
        ];
        let mut codes: Vec<&str> = limit_errors.iter().map(|error| error.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 8);
        for error in &limit_errors {
            assert!(!error.to_string().is_empty());
        }
        assert!(!RunError::InvalidPluginName.to_string().is_empty());
    }

    /// A long detail is cut and a control character becomes a space, so
    /// the log line stays one readable line.
    #[test]
    fn a_long_or_control_detail_is_shortened_for_the_log() {
        let mut run = Run::new("noisy-plugin", limits(), &[]).expect("a run");
        let long = "x".repeat(MAX_DETAIL_CHARS + 50);
        let recovery = run.report_error(&long);
        assert!(recovery.error().contains(&"x".repeat(MAX_DETAIL_CHARS)));
        assert!(!recovery.error().contains(&"x".repeat(MAX_DETAIL_CHARS + 1)));

        let mut other = Run::new("noisy-plugin", limits(), &[]).expect("a run");
        let recovery = other.report_error("line\nbreak");
        assert!(!recovery.error().contains('\n'));
        assert!(recovery.error().contains("line break"));
    }

    /// Capability names round-trip and only writing files needs a grant.
    #[test]
    fn capability_names_round_trip() {
        for capability in Capability::ALL {
            assert_eq!(Capability::parse(capability.name()), Some(capability));
            assert!(!capability.name().is_empty());
        }
        assert_eq!(Capability::parse("read_everything"), None);
        assert!(Capability::ReadDocument.is_read_only());
        assert!(Capability::ReadFileSystem.is_read_only());
        assert!(!Capability::WriteSelection.is_read_only());
        assert!(!Capability::SubmitPlan.is_read_only());
        assert_eq!(Capability::WriteFileSystem.grant(), Some(Grant::WriteDisk));
        assert_eq!(Capability::ReadDocument.grant(), None);
    }
}
