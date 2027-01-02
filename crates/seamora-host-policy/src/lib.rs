#![forbid(unsafe_code)]

//! Pure safe Rust host policy for text input sessions.
//!
//! This crate owns:
//! - Hotkey validation, down/up pairing, repeat filtering, and bounded callback dispatch
//!   (`hotkey`)
//! - Target snapshot capture models, activity epoch tracking, three-valued guards, and
//!   focus/tab continuity checks (`target`)
//! - Guarded multi-format clipboard backup, version-checked writes, and non-clobbering restore
//!   (`clipboard`)
//! - Dedicated `VoiceTextInjector` with NFC normalization, grapheme-safe Unicode batching,
//!   modifier release waiting, control-character sanitization, and word-reset synchronization
//!   (`inject`)
//! - Single-active-session, single-use-permit host state machine backed by a fakeable monotonic
//!   clock and cryptographically secure 128-bit session IDs (`session`)
//!
//! By design this crate has zero OS hooks, zero IPC/network/audio dependencies, and does not pull
//! in the Vietnamese typing engine (`seamora-core`) or GUI (`iced`).

pub mod clipboard;
pub mod hotkey;
pub mod inject;
pub mod password_guard;
pub mod session;
pub mod target;

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Private marker (`"SMKY"`) attached to keyboard-engine injected events so hooks ignore their own
/// typing edits. Markers are strictly for self-event filtering, NEVER for peer authentication.
pub const KEYBOARD_INJECTION_MARKER: u64 = 0x534D_4B59;

/// Private marker (`"SMVC"`) attached to voice-injected events so CakCak and standalone Host can
/// distinguish voice output from keyboard edits. Never used for authentication.
pub const VOICE_INJECTION_MARKER: u64 = 0x534D_5643;

/// Reserved virtual keycode (`0xFF`) used on macOS for an in-band zero-delta
/// `CGEventType::FlagsChanged` word-reset sentinel emitted immediately before direct
/// `AXSelectedText` insertion so CakCak's `CGEventTap` resets its active Vietnamese word buffer
/// synchronously in WindowServer FIFO order without emitting any text or beep.
pub const VOICE_RESET_SENTINEL_KEYCODE: u16 = 0xFF;

/// Provenance of an OS input event for loop avoidance and activity accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventOrigin {
    /// Physical hardware input from the user.
    Physical,
    /// Synthetic event emitted by the keyboard typing engine (`KEYBOARD_INJECTION_MARKER`).
    KeyboardInjected,
    /// Synthetic event emitted by the voice text injector (`VOICE_INJECTION_MARKER`).
    VoiceInjected,
    /// Synthetic event injected by an unrelated external tool.
    ExternalSynthetic,
}

impl EventOrigin {
    /// Classify an OS event using its optional private marker and OS synthetic flag.
    ///
    /// Markers are strictly advisory for ignoring self-injected events and are never trusted for
    /// authorization or peer authentication.
    pub fn from_marker(marker: Option<u64>, os_injected_flag: bool) -> Self {
        match marker {
            Some(KEYBOARD_INJECTION_MARKER) => Self::KeyboardInjected,
            Some(VOICE_INJECTION_MARKER) => Self::VoiceInjected,
            _ if os_injected_flag => Self::ExternalSynthetic,
            _ => Self::Physical,
        }
    }

    pub fn is_self_injected(self) -> bool {
        matches!(self, Self::KeyboardInjected | Self::VoiceInjected)
    }
}

/// Monotonic timestamp in milliseconds since an arbitrary non-decreasing epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct MonotonicTime(pub u64);

impl MonotonicTime {
    pub const ZERO: Self = Self(0);

    pub const fn from_millis(ms: u64) -> Self {
        Self(ms)
    }

    pub const fn as_millis(self) -> u64 {
        self.0
    }

    pub fn saturating_add(self, duration: Duration) -> Self {
        let delta = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(delta))
    }

    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

/// Monotonic clock abstraction enabling deterministic fake-clock tests.
pub trait Clock {
    fn now(&self) -> MonotonicTime;
}

/// Production monotonic clock anchored to process start / creation time.
#[derive(Debug, Clone)]
pub struct SystemMonotonicClock {
    origin: Instant,
}

impl SystemMonotonicClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemMonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemMonotonicClock {
    fn now(&self) -> MonotonicTime {
        let ms = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        MonotonicTime(ms)
    }
}

/// Thread-safe deterministic monotonic clock for unit and integration tests.
#[derive(Debug)]
pub struct FakeClock {
    now_ms: AtomicU64,
}

impl FakeClock {
    pub fn new(start_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(start_ms),
        }
    }

    pub fn set(&self, time: MonotonicTime) {
        self.now_ms.store(time.as_millis(), Ordering::Release);
    }

    pub fn advance(&self, duration: Duration) -> MonotonicTime {
        let delta = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        let prev = self.now_ms.fetch_add(delta, Ordering::AcqRel);
        MonotonicTime(prev.saturating_add(delta))
    }

    pub fn advance_ms(&self, ms: u64) -> MonotonicTime {
        self.advance(Duration::from_millis(ms))
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Clock for FakeClock {
    fn now(&self) -> MonotonicTime {
        MonotonicTime(self.now_ms.load(Ordering::Acquire))
    }
}

/// Cryptographically random 128-bit session identifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId([u8; 16]);

impl SessionId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0u8; 16]
    }

    /// Lowercase 32-character hexadecimal encoding matching IPC protocol v1.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(32);
        for &b in &self.0 {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
        out
    }

    /// Parse a 32-character hexadecimal session identifier.
    pub fn from_hex(s: &str) -> Option<Self> {
        let raw = s.as_bytes();
        if raw.len() != 32 {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, chunk) in raw.as_chunks::<2>().0.iter().enumerate() {
            let hi = decode_hex_nibble(chunk[0])?;
            let lo = decode_hex_nibble(chunk[1])?;
            out[i] = (hi << 4) | lo;
        }
        Some(Self(out))
    }
}

fn decode_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SessionId({})", self.to_hex())
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// Error returned when a secure 128-bit session identifier cannot be generated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdGenerationError {
    /// OS CSPRNG failed to supply entropy.
    EntropyUnavailable,
    /// Entropy source produced an invalid all-zero identifier repeatedly.
    DegenerateEntropy,
}

impl fmt::Display for IdGenerationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EntropyUnavailable => f.write_str("OS CSPRNG entropy unavailable"),
            Self::DegenerateEntropy => f.write_str("entropy source produced degenerate zero ID"),
        }
    }
}

impl std::error::Error for IdGenerationError {}

/// Source of 128-bit session identifiers.
pub trait SessionIdGenerator {
    fn next_session_id(&mut self) -> Result<SessionId, IdGenerationError>;
}

/// Production CSPRNG 128-bit session ID generator backed by `getrandom`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SecureRandomIdGenerator;

impl SecureRandomIdGenerator {
    pub const fn new() -> Self {
        Self
    }
}

impl SessionIdGenerator for SecureRandomIdGenerator {
    fn next_session_id(&mut self) -> Result<SessionId, IdGenerationError> {
        for _ in 0..4 {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|_| IdGenerationError::EntropyUnavailable)?;
            let id = SessionId::from_bytes(bytes);
            if !id.is_zero() {
                return Ok(id);
            }
        }
        Err(IdGenerationError::DegenerateEntropy)
    }
}

/// Deterministic 128-bit session ID generator for tests.
#[derive(Debug, Clone)]
pub struct FakeIdGenerator {
    next_counter: u128,
    fail_next: bool,
}

impl FakeIdGenerator {
    pub fn new(start: u128) -> Self {
        Self {
            next_counter: start.max(1),
            fail_next: false,
        }
    }

    pub fn set_fail_next(&mut self, fail: bool) {
        self.fail_next = fail;
    }
}

impl Default for FakeIdGenerator {
    fn default() -> Self {
        Self::new(1)
    }
}

impl SessionIdGenerator for FakeIdGenerator {
    fn next_session_id(&mut self) -> Result<SessionId, IdGenerationError> {
        if self.fail_next {
            self.fail_next = false;
            return Err(IdGenerationError::EntropyUnavailable);
        }
        let value = self.next_counter;
        self.next_counter = self.next_counter.wrapping_add(1).max(1);
        Ok(SessionId::from_bytes(value.to_be_bytes()))
    }
}

/// Error returned when a bounded hook callback queue is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFullError<T> {
    pub dropped: T,
}

/// Fixed-capacity non-blocking FIFO queue for hook-to-policy signals.
///
/// Hook callbacks must never block waiting on IPC or STT. When this queue reaches capacity,
/// callers reject new items immediately and signal safe session cancellation.
#[derive(Debug, Clone)]
pub struct BoundedSignalQueue<T> {
    capacity: usize,
    items: VecDeque<T>,
    dropped_count: u64,
    overflow_latched: bool,
}

impl<T> BoundedSignalQueue<T> {
    /// Create a bounded queue with at least 1 slot.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            items: VecDeque::with_capacity(cap),
            dropped_count: 0,
            overflow_latched: false,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.items.len() >= self.capacity
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    pub fn overflow_latched(&self) -> bool {
        self.overflow_latched
    }

    pub fn take_overflow_latch(&mut self) -> bool {
        let prev = self.overflow_latched;
        self.overflow_latched = false;
        prev
    }

    pub fn try_push(&mut self, item: T) -> Result<(), QueueFullError<T>> {
        if self.items.len() >= self.capacity {
            self.dropped_count = self.dropped_count.saturating_add(1);
            self.overflow_latched = true;
            return Err(QueueFullError { dropped: item });
        }
        self.items.push_back(item);
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    pub fn drain_all(&mut self) -> Vec<T> {
        self.items.drain(..).collect()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Thread-safe non-blocking bounded queue suitable for pushing signals from a hook callback thread.
#[derive(Debug)]
pub struct SharedSignalQueue<T> {
    inner: Mutex<BoundedSignalQueue<T>>,
    overflow_flag: AtomicBool,
}

impl<T> SharedSignalQueue<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(BoundedSignalQueue::new(capacity)),
            overflow_flag: AtomicBool::new(false),
        }
    }

    /// Attempt to push without waiting on IPC/STT. If the queue is full (or poisoned), sets the
    /// overflow latch so the policy loop cancels any active session safely.
    pub fn try_push(&self, item: T) -> Result<(), QueueFullError<T>> {
        let Ok(mut guard) = self.inner.lock() else {
            self.overflow_flag.store(true, Ordering::Release);
            return Err(QueueFullError { dropped: item });
        };
        match guard.try_push(item) {
            Ok(()) => Ok(()),
            Err(err) => {
                self.overflow_flag.store(true, Ordering::Release);
                Err(err)
            }
        }
    }

    pub fn take_overflow_flag(&self) -> bool {
        let flag = self.overflow_flag.swap(false, Ordering::AcqRel);
        if let Ok(mut guard) = self.inner.lock() {
            flag | guard.take_overflow_latch()
        } else {
            true
        }
    }

    pub fn drain_all(&self) -> Vec<T> {
        let Ok(mut guard) = self.inner.lock() else {
            self.overflow_flag.store(true, Ordering::Release);
            return Vec::new();
        };
        guard.drain_all()
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Shared word-buffer reset flag synchronized directly between voice injection and CakCak's
/// `HookProcessor`.
///
/// Setting this flag before voice injection (both direct Unicode and clipboard paste) guarantees
/// CakCak calls `reset_word()` before the next physical keystroke, even when clipboard paste does
/// not traverse the keyboard hook.
#[derive(Debug, Default)]
pub struct WordResetSync {
    reset_pending: AtomicBool,
}

impl WordResetSync {
    pub const fn new() -> Self {
        Self {
            reset_pending: AtomicBool::new(false),
        }
    }

    /// Mark that voice text is about to be inserted and the typing engine must flush/reset its
    /// active word buffer before processing the next physical keystroke.
    pub fn request_reset(&self) {
        self.reset_pending.store(true, Ordering::Release);
    }

    /// Consume the pending reset flag (called by CakCak before processing the next real key).
    pub fn take_reset_request(&self) -> bool {
        self.reset_pending.swap(false, Ordering::AcqRel)
    }

    pub fn is_pending(&self) -> bool {
        self.reset_pending.load(Ordering::Acquire)
    }
}
