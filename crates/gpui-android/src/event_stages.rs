//! Pure event-loop stage helpers for the Android backend.
//!
//! The Android JNI event loop (`android::jni::run_event_loop`) is structured
//! as **poll → decode → dispatch → draw**. The stage *decisions* live here as
//! pure, platform-free functions so they are unit-testable on any host; the
//! Android-only glue in `android::jni` / `android::window` maps NDK types onto
//! them and performs the effects.
//!
//! Keeping the predicates here (rather than inline in the loop) is what makes
//! the loop's complexity testable: every branch below has a unit test.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Frame-pump cadence used when momentum scrolling or a fling animation needs
/// continuous frames. Mirrors `android::jni::FRAME_POLL_INTERVAL`.
pub const FRAME_POLL_INTERVAL: Duration = Duration::from_millis(8);

/// Fallback `VSync` period (~60 Hz) used until `AChoreographer` reports two
/// consecutive frame timestamps. Prevents over-polling a 60 Hz panel at 120 Hz.
pub const DEFAULT_VSYNC_INTERVAL: Duration = Duration::from_nanos(16_666_667);

/// Lower bound for plausible display refresh periods (250 Hz = 4 ms).
const MIN_PLAUSIBLE_VSYNC_NS: u64 = 4_000_000;
/// Upper bound for plausible display refresh periods (20 Hz = 50 ms); gaps
/// longer than this reflect an idle pause rather than a refresh period.
const MAX_PLAUSIBLE_VSYNC_NS: u64 = 50_000_000;

/// Dirty-gated, `VSync`-aligned frame pacer for the Android event loop.
///
/// Separates *render demand* (`needs_render`) from *`VSync` delivery*
/// (`AChoreographer` callbacks):
/// - Idle ticks (`needs_render == false`) never arm `AChoreographer` and never
///   trigger a render, avoiding wasted 120 Hz work and thermal throttling.
/// - Dirty ticks arm at most one `AChoreographer` callback (`arm_vsync`) and
///   wait for the hardware `VSync` before rendering.
/// - Consecutive `VSync` timestamps derive the display's true refresh period
///   (e.g., 60 / 90 / 120 Hz) for `PlatformDisplay::refresh_interval` and
///   fallback pacing.
/// - Under thermal throttling (`ThermalLevel != Nominal`), intermediate `VSync`
///   ticks inside the throttled cadence are skipped cleanly.
#[derive(Debug, Default)]
pub struct VsyncPacer {
    needs_render: AtomicBool,
    vsync_armed: AtomicBool,
    vsync_ready: AtomicBool,
    vsync_period_ns: AtomicU64,
    last_vsync_ns: AtomicU64,
    last_rendered_vsync_ns: AtomicU64,
}

impl VsyncPacer {
    /// Create a clean pacer with no pending render demand.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark the window dirty so the next `VSync` will render a frame.
    /// Returns `true` if this transitioned the pacer from clean to dirty.
    pub fn mark_dirty(&self) -> bool {
        !self.needs_render.swap(true, Ordering::AcqRel)
    }

    /// Whether a render has been requested since the last frame was consumed.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.needs_render.load(Ordering::Acquire)
    }

    /// Claim the right to post a single `AChoreographer` frame callback when
    /// dirty and no callback is currently in flight.
    ///
    /// Returns `true` at most once per `VSync` cycle until [`on_vsync`](Self::on_vsync)
    /// or [`reset_vsync`](Self::reset_vsync) runs.
    pub fn arm_vsync(&self) -> bool {
        if !self.needs_render.load(Ordering::Acquire) {
            return false;
        }
        self.vsync_armed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Whether an `AChoreographer` callback is currently armed and awaiting delivery.
    #[must_use]
    pub fn is_vsync_armed(&self) -> bool {
        self.vsync_armed.load(Ordering::Acquire)
    }

    /// Whether a `VSync` signal has arrived and not yet been consumed.
    #[must_use]
    pub fn is_vsync_ready(&self) -> bool {
        self.vsync_ready.load(Ordering::Acquire)
    }

    /// Record a hardware `VSync` tick from `AChoreographer`.
    ///
    /// Updates the measured display refresh interval from consecutive
    /// timestamps and marks `VSync` ready only if a render is actually needed.
    pub fn on_vsync(&self, frame_time_nanos: i64) {
        self.vsync_armed.store(false, Ordering::Release);
        if let Ok(ts) = u64::try_from(frame_time_nanos)
            && ts > 0
        {
            let prev = self.last_vsync_ns.swap(ts, Ordering::AcqRel);
            if prev > 0 && ts > prev {
                let delta = ts - prev;
                if (MIN_PLAUSIBLE_VSYNC_NS..=MAX_PLAUSIBLE_VSYNC_NS).contains(&delta) {
                    let current = self.vsync_period_ns.load(Ordering::Acquire);
                    // Ignore multi-frame idle/skipped gaps (> 1.5x current period)
                    // while still adapting immediately to faster refresh rates or
                    // gentle VRR shifts.
                    if current == 0 || delta <= current + (current / 2) {
                        self.vsync_period_ns.store(delta, Ordering::Release);
                    }
                }
            }
        }
        if self.needs_render.load(Ordering::Acquire) {
            self.vsync_ready.store(true, Ordering::Release);
        }
    }

    /// Explicitly set the display refresh interval (e.g., from display metrics).
    pub fn set_refresh_interval(&self, interval: Duration) {
        if let Ok(ns) = u64::try_from(interval.as_nanos())
            && (MIN_PLAUSIBLE_VSYNC_NS..=MAX_PLAUSIBLE_VSYNC_NS).contains(&ns)
        {
            self.vsync_period_ns.store(ns, Ordering::Release);
        }
    }

    /// Observed or configured hardware refresh interval, if known.
    #[must_use]
    pub fn refresh_interval(&self) -> Option<Duration> {
        let ns = self.vsync_period_ns.load(Ordering::Acquire);
        (ns > 0).then(|| Duration::from_nanos(ns))
    }

    /// Effective target frame interval combining the panel refresh period and
    /// any active thermal throttling band.
    #[must_use]
    pub fn effective_frame_interval(&self, thermal: ThermalLevel) -> Duration {
        let panel = self.refresh_interval().unwrap_or(DEFAULT_VSYNC_INTERVAL);
        panel.max(thermal.frame_interval())
    }

    /// Decide whether a frame should be rendered on this iteration.
    ///
    /// - Never renders when clean (`needs_render == false`).
    /// - When `AChoreographer` is active, waits until `vsync_ready` is set and
    ///   enforces thermal throttling cadence across consecutive `VSync` ticks.
    /// - When `AChoreographer` is unavailable (fallback/headless), renders as
    ///   soon as dirty.
    pub fn ready_to_render(&self, choreographer_active: bool, thermal: ThermalLevel) -> bool {
        if !self.needs_render.load(Ordering::Acquire) {
            return false;
        }
        if !choreographer_active {
            return true;
        }
        if !self.vsync_ready.load(Ordering::Acquire) {
            return false;
        }
        if thermal != ThermalLevel::Nominal {
            let last_rendered = self.last_rendered_vsync_ns.load(Ordering::Acquire);
            let current_vsync = self.last_vsync_ns.load(Ordering::Acquire);
            let min_gap = u64::try_from(thermal.frame_interval().as_nanos()).unwrap_or(u64::MAX);
            if last_rendered > 0
                && current_vsync > last_rendered
                && current_vsync - last_rendered < min_gap
            {
                // Skip this intermediate VSync tick; keep `needs_render` set so
                // the caller arms the next VSync.
                self.vsync_ready.store(false, Ordering::Release);
                return false;
            }
        }
        true
    }

    /// Consume render demand and `VSync` readiness right before invoking the
    /// frame callback. Any re-dirtying during the frame callback sets
    /// `needs_render` again for the next `VSync`.
    pub fn consume_render(&self) -> bool {
        let current_vsync = self.last_vsync_ns.load(Ordering::Acquire);
        if current_vsync > 0 {
            self.last_rendered_vsync_ns
                .store(current_vsync, Ordering::Release);
        }
        self.vsync_ready.store(false, Ordering::Release);
        self.needs_render.swap(false, Ordering::AcqRel)
    }

    /// Clear in-flight `VSync` arming/readiness (e.g., on pause or surface loss)
    /// so resume cleanly re-arms when dirty.
    pub fn reset_vsync(&self) {
        self.vsync_armed.store(false, Ordering::Release);
        self.vsync_ready.store(false, Ordering::Release);
    }
}

/// One-shot frame demand registered by GPUI's `schedule_frame`.
///
/// `Window::on_next_frame` (and any dirtying refresh) ends in
/// `PlatformWindow::schedule_frame`; without recording that here, the
/// event loop has no wake source for a one-shot animation and can block
/// in the poll indefinitely. The flag is one-shot, not a polling mode:
/// [`take`](Self::take) at frame delivery clears it, so the loop wakes
/// at frame cadence for a single frame unless the frame's own callback
/// schedules another (continuous animation).
#[derive(Debug, Default)]
pub struct ScheduledFrame {
    pending: std::sync::atomic::AtomicBool,
}

impl ScheduledFrame {
    /// Create an empty (no frame demanded) schedule flag.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one demanded frame (idempotent until delivered).
    pub fn schedule(&self) {
        self.pending
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether a demanded frame is still undelivered.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Consume the demand at frame delivery; returns whether one was pending.
    pub fn take(&self) -> bool {
        self.pending
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

/// Decide how long the event loop may block waiting for OS events.
///
/// * `needs_frame_pump` — momentum scroll / fling animation is active or a
///   [`ScheduledFrame`] is pending (GPUI `schedule_frame` demand, e.g. a
///   one-shot `on_next_frame` animation), so the loop must wake at frame
///   cadence instead of blocking indefinitely.
/// * `next_delayed_task` — how long until the next delayed main-thread task is
///   due, if any.
///
/// Returns `None` to block indefinitely, otherwise the wake timeout.
pub fn frame_poll_timeout(
    needs_frame_pump: bool,
    next_delayed_task: Option<Duration>,
) -> Option<Duration> {
    frame_poll_timeout_with_interval(needs_frame_pump, FRAME_POLL_INTERVAL, next_delayed_task)
}

/// [`frame_poll_timeout`] with an explicit pump cadence (thermal slowdown).
pub fn frame_poll_timeout_with_interval(
    needs_frame_pump: bool,
    pump_interval: Duration,
    next_delayed_task: Option<Duration>,
) -> Option<Duration> {
    if needs_frame_pump {
        Some(pump_interval)
    } else {
        next_delayed_task
    }
}

/// `VSync`-aware poll timeout for the Android `ALooper`.
///
/// * When `!needs_render` (idle), blocks until `next_delayed_task` (or
///   indefinitely when `None`).
/// * When `vsync_ready` is already set, returns `Some(Duration::ZERO)` so the
///   frame renders without extra sleep.
/// * When `AChoreographer` is active and `vsync_armed`, lets `ALooper` block
///   on the choreographer's file descriptor (bounded only by `next_delayed_task`)
///   instead of waking on a fixed 120 Hz poll timer.
/// * When `AChoreographer` is unavailable, falls back to `frame_interval`
///   clamped to `next_delayed_task` if sooner.
#[allow(clippy::fn_params_excessive_bools)]
pub fn frame_poll_timeout_vsync(
    needs_render: bool,
    choreographer_active: bool,
    vsync_armed: bool,
    vsync_ready: bool,
    frame_interval: Duration,
    next_delayed_task: Option<Duration>,
) -> Option<Duration> {
    if !needs_render {
        return next_delayed_task;
    }
    if vsync_ready {
        return Some(Duration::ZERO);
    }
    if choreographer_active && vsync_armed {
        return next_delayed_task;
    }
    Some(match next_delayed_task {
        Some(delay) => delay.min(frame_interval),
        None => frame_interval,
    })
}

/// Decide whether the platform tick should poll `PowerManager` over JNI.
///
/// Returns `false` when no thermal listener is registered, when Java's
/// `OnThermalStatusChangedListener` push path is already active, or when the
/// device API does not support `getCurrentThermalStatus()`.
#[must_use]
pub const fn should_poll_thermal_state(
    has_listener: bool,
    push_active: bool,
    jni_unsupported: bool,
) -> bool {
    has_listener && !push_active && !jni_unsupported
}

/// Android `PowerManager` thermal status (0 none .. 6 shutdown),
/// reduced to the bands the frame pump reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ThermalLevel {
    /// No thermal constraint (statuses 0-1).
    #[default]
    Nominal,
    /// Moderate throttling (status 2): halve the pump cadence.
    Moderate,
    /// Severe throttling (status 3): quarter cadence.
    Severe,
    /// Critical or worse (status 4+): minimal cadence.
    Critical,
}

impl ThermalLevel {
    /// Map an Android `PowerManager.THERMAL_STATUS_*` value.
    #[must_use]
    pub fn from_android_status(status: u32) -> Self {
        match status {
            0 | 1 => Self::Nominal,
            2 => Self::Moderate,
            3 => Self::Severe,
            _ => Self::Critical,
        }
    }

    /// Frame-pump cadence under this thermal level. Momentum and
    /// scheduled frames still run, just less often, so the device can
    /// shed heat instead of being throttled harder by the OS.
    #[must_use]
    pub fn frame_interval(self) -> Duration {
        match self {
            Self::Nominal => FRAME_POLL_INTERVAL,
            Self::Moderate => Duration::from_millis(16),
            Self::Severe => Duration::from_millis(33),
            Self::Critical => Duration::from_millis(50),
        }
    }
}

/// Decide whether the loop should pump a GPUI frame this iteration.
///
/// All conditions must hold: the window is initialised (`init_done`) and the
/// app is foregrounded (`active`), and at least one wake source fired:
/// `force_frame` (first frame after poll), `event_woke` (an OS event arrived),
/// `main_wake` (a main-thread task was dispatched), or `needs_pump`
/// (momentum scroll / fling animation in progress, or a pending
/// [`ScheduledFrame`]).
// The flags are independent wake conditions with no natural grouping;
// bundling them would churn the platform event-loop call sites.
#[allow(clippy::fn_params_excessive_bools)]
pub fn should_pump_frame(
    init_done: bool,
    active: bool,
    force_frame: bool,
    event_woke: bool,
    main_wake: bool,
    needs_pump: bool,
) -> bool {
    init_done && active && (force_frame || event_woke || main_wake || needs_pump)
}

/// Dirty-gated, `VSync`-aware frame-pump predicate.
///
/// Unlike [`should_pump_frame`], idle wakes or `VSync` ticks without
/// `needs_render` never schedule a render pass.
#[allow(clippy::fn_params_excessive_bools)]
#[must_use]
pub const fn should_pump_frame_gated(
    init_done: bool,
    active: bool,
    needs_render: bool,
    vsync_ready: bool,
    choreographer_active: bool,
) -> bool {
    init_done && active && needs_render && (!choreographer_active || vsync_ready)
}

/// Motion-event kind, independent of the NDK input types.
///
/// The Android-only layer maps `android_activity::input::MotionAction` onto
/// this enum so the per-pointer decode below stays testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionKind {
    Down,
    PointerDown,
    Up,
    PointerUp,
    Move,
    Cancel,
    Other,
}

/// Masked touch actions delivered to `AndroidWindow::handle_touch`.
/// These match the `AMOTION_EVENT_ACTION_*` constants used by the window.
pub const TOUCH_ACTION_DOWN: u32 = 0;
pub const TOUCH_ACTION_UP: u32 = 1;
pub const TOUCH_ACTION_MOVE: u32 = 2;
/// Cancellation must remain distinct from a normal release for direct contacts.
pub const TOUCH_ACTION_CANCEL: u32 = 3;

/// Lifecycle stage for one independent contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactPhase {
    /// A new contact began.
    Down,
    /// An active contact moved.
    Move,
    /// A contact ended normally.
    Up,
    /// The platform cancelled a contact.
    Cancel,
}

/// Updates adapter-side gesture ownership and reports whether compatibility
/// mouse/scroll/pinch synthesis must be suppressed for this sample.
pub fn route_direct_contact<S: std::hash::BuildHasher>(
    claimed: &mut HashSet<i32, S>,
    id: i32,
    phase: ContactPhase,
    captured_on_down: bool,
) -> bool {
    if phase == ContactPhase::Down {
        claimed.remove(&id);
        if captured_on_down {
            claimed.insert(id);
            return true;
        }
        return false;
    }

    let was_claimed = claimed.contains(&id);
    if was_claimed && matches!(phase, ContactPhase::Up | ContactPhase::Cancel) {
        claimed.remove(&id);
    }
    was_claimed
}

/// Decode one pointer slot of a motion event.
///
/// * `Down` / `Up` / `Cancel` apply to every pointer slot.
/// * `PointerDown` / `PointerUp` apply only to the slot at `pointer_index`.
/// * `Move` applies to every slot.
/// * `Other` (hover, scroll, button, …) is skipped.
///
/// Returns the masked action to dispatch, or `None` to skip the slot.
pub fn decode_motion_slot(kind: MotionKind, pointer_index: usize, slot: usize) -> Option<u32> {
    match kind {
        MotionKind::Down => Some(TOUCH_ACTION_DOWN),
        MotionKind::Up => Some(TOUCH_ACTION_UP),
        MotionKind::Cancel => Some(TOUCH_ACTION_CANCEL),
        MotionKind::PointerDown => (slot == pointer_index).then_some(TOUCH_ACTION_DOWN),
        MotionKind::PointerUp => (slot == pointer_index).then_some(TOUCH_ACTION_UP),
        MotionKind::Move => Some(TOUCH_ACTION_MOVE),
        MotionKind::Other => None,
    }
}

/// Key-event direction, independent of the NDK input types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    Press,
    Release,
}

impl KeyDirection {
    /// The `action` integer stored in `android::AndroidKeyEvent`
    /// (`ACTION_DOWN = 0`, `ACTION_UP = 1`).
    pub fn action_int(self) -> i32 {
        match self {
            KeyDirection::Press => 0,
            KeyDirection::Release => 1,
        }
    }
}

/// Decode a raw key-event action integer into a direction.
///
/// Returns `None` for anything other than down/up (e.g. `ACTION_MULTIPLE`),
/// which the loop reports as unhandled so the OS can route it elsewhere.
pub fn decode_key_action(action: i32) -> Option<KeyDirection> {
    match action {
        0 => Some(KeyDirection::Press),
        1 => Some(KeyDirection::Release),
        _ => None,
    }
}

/// Decide whether an IME cursor-anchor update must be sent to Java.
///
/// Returns `true` on the first update (`last` is `None`) or when the caret
/// origin/height changed since the last sent update. The caller records the
/// new bounds only when the JNI update succeeds, so a failed update is
/// retried on the next keystroke instead of being dropped.
pub fn ime_anchor_changed(last: Option<(f32, f32, f32)>, x: f32, y: f32, h: f32) -> bool {
    last != Some((x, y, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_blocks_without_frame_or_delayed_work() {
        assert_eq!(frame_poll_timeout(false, None), None);
        assert_eq!(
            frame_poll_timeout(false, Some(Duration::from_millis(25))),
            Some(Duration::from_millis(25))
        );
        // Frame pump wins over delayed work: momentum needs frame cadence.
        assert_eq!(
            frame_poll_timeout(true, Some(Duration::from_secs(1))),
            Some(FRAME_POLL_INTERVAL)
        );
        assert_eq!(frame_poll_timeout(true, None), Some(FRAME_POLL_INTERVAL));
    }

    #[test]
    fn scheduled_frame_is_a_one_shot_wake_source() {
        let scheduled = ScheduledFrame::new();
        assert!(!scheduled.is_pending());
        assert_eq!(frame_poll_timeout(scheduled.is_pending(), None), None);
        // A one-shot animation registers demand with no input, momentum,
        // or delayed task: the poll must wake at frame cadence.
        scheduled.schedule();
        scheduled.schedule();
        assert!(scheduled.is_pending());
        assert_eq!(
            frame_poll_timeout(scheduled.is_pending(), None),
            Some(FRAME_POLL_INTERVAL)
        );
        assert!(should_pump_frame(
            true,
            true,
            false,
            false,
            false,
            scheduled.is_pending()
        ));
        // Delivery consumes the demand: the loop may block again.
        assert!(scheduled.take());
        assert!(!scheduled.take());
        assert_eq!(frame_poll_timeout(scheduled.is_pending(), None), None);
        // A callback that re-schedules during its frame (continuous
        // animation) keeps exactly one frame of demand outstanding.
        scheduled.schedule();
        assert!(scheduled.take());
        scheduled.schedule();
        assert!(scheduled.is_pending());
    }

    #[test]
    fn thermal_levels_slow_the_frame_pump() {
        assert_eq!(ThermalLevel::from_android_status(0), ThermalLevel::Nominal);
        assert_eq!(ThermalLevel::from_android_status(1), ThermalLevel::Nominal);
        assert_eq!(ThermalLevel::from_android_status(2), ThermalLevel::Moderate);
        assert_eq!(ThermalLevel::from_android_status(3), ThermalLevel::Severe);
        assert_eq!(ThermalLevel::from_android_status(6), ThermalLevel::Critical);
        assert_eq!(ThermalLevel::Nominal.frame_interval(), FRAME_POLL_INTERVAL);
        assert!(ThermalLevel::Critical.frame_interval() > ThermalLevel::Severe.frame_interval());
        assert!(ThermalLevel::Severe.frame_interval() > ThermalLevel::Moderate.frame_interval());
        assert_eq!(
            frame_poll_timeout_with_interval(
                true,
                ThermalLevel::Severe.frame_interval(),
                Some(Duration::from_secs(1))
            ),
            Some(Duration::from_millis(33))
        );
    }

    #[test]
    fn frame_pump_requires_init_active_and_a_wake_source() {
        // No wake source → no frame.
        assert!(!should_pump_frame(true, true, false, false, false, false));
        // Each wake source alone suffices when initialised and active.
        assert!(should_pump_frame(true, true, true, false, false, false));
        assert!(should_pump_frame(true, true, false, true, false, false));
        assert!(should_pump_frame(true, true, false, false, true, false));
        assert!(should_pump_frame(true, true, false, false, false, true));
        // Uninitialised surface or backgrounded app → no frame.
        assert!(!should_pump_frame(false, true, true, true, true, true));
        assert!(!should_pump_frame(true, false, true, true, true, true));
    }

    #[test]
    fn motion_decode_covers_all_pointer_slots() {
        // Down/Up/Move/Cancel dispatch for every slot.
        for slot in 0..3 {
            assert_eq!(
                decode_motion_slot(MotionKind::Down, 1, slot),
                Some(TOUCH_ACTION_DOWN)
            );
            assert_eq!(
                decode_motion_slot(MotionKind::Up, 1, slot),
                Some(TOUCH_ACTION_UP)
            );
            assert_eq!(
                decode_motion_slot(MotionKind::Move, 1, slot),
                Some(TOUCH_ACTION_MOVE)
            );
            // Cancel remains distinct for direct contact cleanup.
            assert_eq!(
                decode_motion_slot(MotionKind::Cancel, 1, slot),
                Some(TOUCH_ACTION_CANCEL)
            );
        }
        // PointerDown/PointerUp dispatch only the changed pointer.
        assert_eq!(
            decode_motion_slot(MotionKind::PointerDown, 1, 1),
            Some(TOUCH_ACTION_DOWN)
        );
        assert_eq!(decode_motion_slot(MotionKind::PointerDown, 1, 0), None);
        assert_eq!(
            decode_motion_slot(MotionKind::PointerUp, 2, 2),
            Some(TOUCH_ACTION_UP)
        );
        assert_eq!(decode_motion_slot(MotionKind::PointerUp, 2, 0), None);
        // Hover/scroll/button actions are skipped.
        assert_eq!(decode_motion_slot(MotionKind::Other, 0, 0), None);
    }

    #[test]
    fn key_decode_round_trips_through_action_int() {
        assert_eq!(
            decode_key_action(KeyDirection::Press.action_int()),
            Some(KeyDirection::Press)
        );
        assert_eq!(
            decode_key_action(KeyDirection::Release.action_int()),
            Some(KeyDirection::Release)
        );
        // ACTION_MULTIPLE and garbage are unhandled.
        assert_eq!(decode_key_action(2), None);
        assert_eq!(decode_key_action(-1), None);
    }

    #[test]
    fn ime_anchor_updates_only_on_change() {
        // First update always goes out.
        assert!(ime_anchor_changed(None, 10.0, 20.0, 16.0));
        // Identical caret → coalesced, no JNI.
        assert!(!ime_anchor_changed(
            Some((10.0, 20.0, 16.0)),
            10.0,
            20.0,
            16.0
        ));
        // Any component change → new update.
        assert!(ime_anchor_changed(
            Some((10.0, 20.0, 16.0)),
            11.0,
            20.0,
            16.0
        ));
        assert!(ime_anchor_changed(
            Some((10.0, 20.0, 16.0)),
            10.0,
            21.0,
            16.0
        ));
        assert!(ime_anchor_changed(
            Some((10.0, 20.0, 16.0)),
            10.0,
            20.0,
            18.0
        ));
        // Zero-size bounds are still a real (changed) position.
        assert!(ime_anchor_changed(None, 0.0, 0.0, 0.0));
        assert!(!ime_anchor_changed(Some((0.0, 0.0, 0.0)), 0.0, 0.0, 0.0));
    }

    #[test]
    fn outside_contact_keeps_compatibility_gestures() {
        let mut claims = HashSet::new();
        assert!(!route_direct_contact(
            &mut claims,
            4,
            ContactPhase::Down,
            false
        ));
        assert!(!route_direct_contact(
            &mut claims,
            4,
            ContactPhase::Move,
            false
        ));
        assert!(!route_direct_contact(
            &mut claims,
            4,
            ContactPhase::Up,
            false
        ));
        assert!(claims.is_empty());
    }

    #[test]
    fn owned_vertical_drag_and_two_contacts_suppress_synthesis_independently() {
        let mut claims = HashSet::new();
        assert!(route_direct_contact(
            &mut claims,
            1,
            ContactPhase::Down,
            true
        ));
        assert!(route_direct_contact(
            &mut claims,
            2,
            ContactPhase::Down,
            true
        ));
        assert!(route_direct_contact(
            &mut claims,
            1,
            ContactPhase::Move,
            false
        ));
        assert!(route_direct_contact(
            &mut claims,
            2,
            ContactPhase::Move,
            false
        ));
        assert!(route_direct_contact(
            &mut claims,
            1,
            ContactPhase::Up,
            false
        ));
        assert!(!route_direct_contact(
            &mut claims,
            1,
            ContactPhase::Move,
            false
        ));
        assert!(route_direct_contact(
            &mut claims,
            2,
            ContactPhase::Cancel,
            false
        ));
        assert!(claims.is_empty());
    }

    #[test]
    fn vsync_pacer_gates_idle_ticks_and_renders_dirty_once_per_vsync() {
        let pacer = VsyncPacer::new();
        assert!(!pacer.is_dirty());
        assert!(
            !pacer.arm_vsync(),
            "clean pacer must not arm AChoreographer"
        );
        assert!(!pacer.ready_to_render(true, ThermalLevel::Nominal));
        assert!(!pacer.ready_to_render(false, ThermalLevel::Nominal));

        // Spurious/idle VSync tick while clean must not trigger a render.
        pacer.on_vsync(1_000_000_000);
        assert!(!pacer.is_vsync_ready());
        assert!(!pacer.ready_to_render(true, ThermalLevel::Nominal));

        // Dirtying allows arming exactly one VSync callback.
        assert!(pacer.mark_dirty());
        assert!(!pacer.mark_dirty());
        assert!(pacer.arm_vsync());
        assert!(
            !pacer.arm_vsync(),
            "duplicate arm while in-flight is ignored"
        );
        assert!(!pacer.ready_to_render(true, ThermalLevel::Nominal));

        // Hardware VSync arrives -> ready to render once.
        pacer.on_vsync(1_016_666_667);
        assert!(!pacer.is_vsync_armed());
        assert!(pacer.is_vsync_ready());
        assert!(pacer.ready_to_render(true, ThermalLevel::Nominal));
        assert!(should_pump_frame_gated(
            true,
            true,
            pacer.is_dirty(),
            pacer.is_vsync_ready(),
            true
        ));

        // Consuming render returns pacer to clean idle state.
        assert!(pacer.consume_render());
        assert!(!pacer.is_dirty());
        assert!(!pacer.is_vsync_ready());
        assert!(!pacer.ready_to_render(true, ThermalLevel::Nominal));
    }

    #[test]
    fn vsync_pacer_derives_refresh_interval_and_applies_thermal_throttling() {
        let pacer = VsyncPacer::new();
        assert_eq!(pacer.refresh_interval(), None);
        assert_eq!(
            pacer.effective_frame_interval(ThermalLevel::Nominal),
            DEFAULT_VSYNC_INTERVAL
        );

        // Two 120 Hz VSync ticks (8.333 ms apart) establish the panel period.
        pacer.mark_dirty();
        pacer.on_vsync(1_000_000_000);
        assert!(pacer.consume_render());

        pacer.mark_dirty();
        pacer.on_vsync(1_008_333_333);
        assert_eq!(
            pacer.refresh_interval(),
            Some(Duration::from_nanos(8_333_333))
        );
        assert_eq!(
            pacer.effective_frame_interval(ThermalLevel::Nominal),
            Duration::from_nanos(8_333_333)
        );
        assert_eq!(
            pacer.effective_frame_interval(ThermalLevel::Severe),
            Duration::from_millis(33)
        );

        // Under Severe thermal throttling (33 ms), the 8.33 ms tick is skipped.
        assert!(!pacer.ready_to_render(true, ThermalLevel::Severe));
        assert!(pacer.is_dirty(), "skipped tick preserves dirty flag");
        assert!(!pacer.is_vsync_ready());

        // Once >= 33 ms has elapsed since the last rendered VSync, render proceeds.
        pacer.on_vsync(1_033_333_333);
        assert!(pacer.ready_to_render(true, ThermalLevel::Severe));
        assert!(pacer.consume_render());

        // Idle gap (> 50 ms) must not corrupt the measured refresh interval.
        pacer.on_vsync(2_000_000_000);
        assert_eq!(
            pacer.refresh_interval(),
            Some(Duration::from_nanos(8_333_333))
        );
    }

    #[test]
    fn frame_poll_timeout_vsync_sleeps_when_idle_or_choreographer_armed() {
        // Idle -> block indefinitely (or until next delayed task).
        assert_eq!(
            frame_poll_timeout_vsync(false, true, false, false, FRAME_POLL_INTERVAL, None),
            None
        );
        assert_eq!(
            frame_poll_timeout_vsync(
                false,
                true,
                false,
                false,
                FRAME_POLL_INTERVAL,
                Some(Duration::from_millis(40))
            ),
            Some(Duration::from_millis(40))
        );
        // Armed AChoreographer -> wait on looper without synthetic 120 Hz timer.
        assert_eq!(
            frame_poll_timeout_vsync(true, true, true, false, FRAME_POLL_INTERVAL, None),
            None
        );
        // VSync ready -> zero-timeout poll so render runs immediately.
        assert_eq!(
            frame_poll_timeout_vsync(true, true, false, true, FRAME_POLL_INTERVAL, None),
            Some(Duration::ZERO)
        );
        // Fallback without choreographer -> use frame interval clamped by delayed task.
        assert_eq!(
            frame_poll_timeout_vsync(
                true,
                false,
                false,
                false,
                DEFAULT_VSYNC_INTERVAL,
                Some(Duration::from_millis(5))
            ),
            Some(Duration::from_millis(5))
        );
    }

    #[test]
    fn thermal_polling_runs_only_when_listener_active_and_push_unavailable() {
        assert!(!should_poll_thermal_state(false, false, false));
        assert!(should_poll_thermal_state(true, false, false));
        assert!(!should_poll_thermal_state(true, true, false));
        assert!(!should_poll_thermal_state(true, false, true));
    }
}
