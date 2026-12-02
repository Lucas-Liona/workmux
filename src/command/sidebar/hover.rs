//! Which tile is grown to show what it cut off, from pointer rests and the
//! expand key.
//!
//! tmux reports pointer motion to the sidebar only while the pointer is over
//! it: nothing marks the moment it leaves. A tile the pointer opened therefore
//! closes on motion over another row, or after a linger with no motion at all.

use std::time::{Duration, Instant};

use crate::config::SidebarHover;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opener {
    Pointer,
    Key,
}

#[derive(Debug)]
pub struct Hover {
    mode: SidebarHover,
    delay: Duration,
    linger: Option<Duration>,
    /// Pane ID of the grown tile. Agents reorder between snapshots, so the
    /// tile is tracked by pane rather than by row.
    open: Option<(String, Opener)>,
    /// Pane the pointer rests on and when it may grow.
    pending: Option<(String, Instant)>,
    last_motion: Option<Instant>,
}

impl Default for Hover {
    fn default() -> Self {
        Self::new(SidebarHover::Expand, Duration::from_millis(300), None)
    }
}

impl Hover {
    pub fn new(mode: SidebarHover, delay: Duration, linger: Option<Duration>) -> Self {
        Self {
            mode,
            delay,
            linger,
            open: None,
            pending: None,
            last_motion: None,
        }
    }

    pub fn configure(&mut self, mode: SidebarHover, delay: Duration, linger: Option<Duration>) {
        *self = Self {
            open: self.open.take(),
            pending: self.pending.take(),
            last_motion: self.last_motion,
            ..Self::new(mode, delay, linger)
        };
        if mode == SidebarHover::Off {
            self.open = None;
            self.pending = None;
        }
    }

    pub fn enabled(&self) -> bool {
        self.mode != SidebarHover::Off
    }

    pub fn open_pane(&self) -> Option<&str> {
        self.open.as_ref().map(|(pane, _)| pane.as_str())
    }

    /// A button went down. A drag sends no motion, so a rest still counting
    /// down, or a pointer-grown tile's linger, would shift the rows under it:
    /// drop the rest and close what the pointer grew. A tile grown with the
    /// key stays. Returns whether the grown tile changed.
    pub fn hold(&mut self) -> bool {
        self.pending = None;
        if matches!(self.open, Some((_, Opener::Pointer))) {
            self.open = None;
            return true;
        }
        false
    }

    /// The pointer moved over `pane`'s tile, or over anything else when
    /// `None`. Returns whether the grown tile changed.
    pub fn pointer_over(&mut self, pane: Option<&str>, now: Instant) -> bool {
        if self.mode == SidebarHover::Off {
            return false;
        }
        self.last_motion = Some(now);
        if pane.is_some() && pane == self.open_pane() {
            return false;
        }
        let closed = self.open.take().is_some();
        let Some(pane) = pane else {
            self.pending = None;
            return closed;
        };
        if self.pending.as_ref().is_none_or(|(p, _)| p != pane) {
            self.pending = Some((pane.to_string(), now + self.delay));
        }
        self.advance(now) || closed
    }

    pub fn pending_pane(&self) -> Option<&str> {
        self.pending.as_ref().map(|(pane, _)| pane.as_str())
    }

    /// The list moved under a still pointer, which now rests on `pane`. A rest
    /// on another tile than before starts its delay over.
    pub fn retarget(&mut self, pane: Option<&str>, now: Instant) {
        if self.pending.is_none() || self.pending_pane() == pane {
            return;
        }
        self.pending = pane.map(|pane| (pane.to_string(), now + self.delay));
    }

    /// The expand key on `pane`'s tile. Returns whether the grown tile changed.
    pub fn toggle(&mut self, pane: &str) -> bool {
        if self.mode == SidebarHover::Off {
            return false;
        }
        self.pending = None;
        if self.open_pane() == Some(pane) {
            self.open = None;
        } else {
            self.open = Some((pane.to_string(), Opener::Key));
        }
        true
    }

    /// When `advance` next has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let grow = self.pending.as_ref().map(|(_, at)| *at);
        let close = self.linger_deadline();
        match (grow, close) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn linger_deadline(&self) -> Option<Instant> {
        match self.open {
            Some((_, Opener::Pointer)) => Some(self.last_motion? + self.linger?),
            _ => None,
        }
    }

    /// Grow a tile whose delay has passed and close one whose linger has.
    /// Returns whether the grown tile changed.
    pub fn advance(&mut self, now: Instant) -> bool {
        if self.pending.as_ref().is_some_and(|(_, at)| *at <= now) {
            let (pane, _) = self.pending.take().expect("checked above");
            self.open = Some((pane, Opener::Pointer));
            return true;
        }
        self.close_if_lingered(now)
    }

    /// Close a pointer-opened tile whose linger has passed, growing nothing.
    pub fn close_if_lingered(&mut self, now: Instant) -> bool {
        if self.linger_deadline().is_some_and(|at| at <= now) {
            self.open = None;
            return true;
        }
        false
    }

    /// Forget a tile whose agent is gone.
    pub fn retain(&mut self, live: impl Fn(&str) -> bool) {
        if self.open.as_ref().is_some_and(|(pane, _)| !live(pane)) {
            self.open = None;
        }
        if self.pending.as_ref().is_some_and(|(pane, _)| !live(pane)) {
            self.pending = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(300);
    const LINGER: Duration = Duration::from_secs(5);

    fn hover() -> Hover {
        Hover::new(SidebarHover::Expand, DELAY, Some(LINGER))
    }

    #[test]
    fn a_press_closes_a_tile_the_pointer_grew() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);
        hover.advance(t + DELAY);

        assert!(hover.hold());
        assert_eq!(hover.open_pane(), None);
    }

    #[test]
    fn a_press_leaves_a_tile_the_key_grew() {
        let mut hover = hover();
        hover.toggle("%1");

        assert!(!hover.hold());
        assert_eq!(hover.open_pane(), Some("%1"));
    }

    #[test]
    fn a_press_cancels_a_rest_before_it_grows() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);

        assert!(!hover.hold());
        assert!(!hover.advance(t + DELAY * 2));
        assert_eq!(hover.open_pane(), None);
        assert_eq!(hover.deadline(), None);
    }

    #[test]
    fn a_rest_shorter_than_the_delay_grows_nothing() {
        let t = Instant::now();
        let mut hover = hover();

        assert!(!hover.pointer_over(Some("%1"), t));
        assert!(!hover.advance(t + DELAY - Duration::from_millis(1)));
        assert_eq!(hover.open_pane(), None);
        assert_eq!(hover.deadline(), Some(t + DELAY));
    }

    #[test]
    fn a_rest_of_the_delay_grows_the_tile_under_the_pointer() {
        let t = Instant::now();
        let mut hover = hover();

        hover.pointer_over(Some("%1"), t);
        // Motion inside the same tile does not restart the delay.
        hover.pointer_over(Some("%1"), t + Duration::from_millis(200));

        assert!(hover.advance(t + DELAY));
        assert_eq!(hover.open_pane(), Some("%1"));
    }

    #[test]
    fn a_sweep_across_tiles_grows_none_of_them() {
        let t = Instant::now();
        let mut hover = hover();

        for (i, pane) in ["%1", "%2", "%3"].into_iter().enumerate() {
            let now = t + Duration::from_millis(100 * i as u64);
            hover.pointer_over(Some(pane), now);
            assert!(!hover.advance(now));
        }
        assert_eq!(hover.open_pane(), None);
        assert_eq!(
            hover.deadline(),
            Some(t + Duration::from_millis(200) + DELAY)
        );
    }

    #[test]
    fn moving_to_another_row_closes_at_once_and_waits_to_grow_the_next() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);
        hover.advance(t + DELAY);

        let moved = t + Duration::from_secs(1);
        assert!(hover.pointer_over(Some("%2"), moved));
        assert_eq!(hover.open_pane(), None);
        assert!(hover.advance(moved + DELAY));
        assert_eq!(hover.open_pane(), Some("%2"));
    }

    #[test]
    fn moving_off_the_tiles_closes_and_disarms() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);
        hover.advance(t + DELAY);
        hover.pointer_over(Some("%2"), t + DELAY);

        assert!(!hover.pointer_over(None, t + DELAY));
        assert_eq!(hover.deadline(), None);
        assert!(!hover.advance(t + DELAY * 3));
        assert_eq!(hover.open_pane(), None);

        hover.pointer_over(Some("%1"), t + DELAY * 4);
        hover.advance(t + DELAY * 5);
        assert!(hover.pointer_over(None, t + DELAY * 5));
    }

    #[test]
    fn a_pointer_opened_tile_closes_after_the_linger_without_motion() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);
        hover.advance(t + DELAY);

        // Motion over the open tile keeps it open.
        let later = t + Duration::from_secs(3);
        hover.pointer_over(Some("%1"), later);
        assert!(!hover.advance(t + LINGER + DELAY));
        assert_eq!(hover.deadline(), Some(later + LINGER));

        assert!(hover.advance(later + LINGER));
        assert_eq!(hover.open_pane(), None);
        assert_eq!(hover.deadline(), None);
    }

    #[test]
    fn without_a_linger_a_tile_stays_open_until_the_pointer_moves_on() {
        let t = Instant::now();
        let mut hover = Hover::new(SidebarHover::Expand, DELAY, None);
        hover.pointer_over(Some("%1"), t);
        hover.advance(t + DELAY);

        assert_eq!(hover.deadline(), None);
        assert!(!hover.advance(t + Duration::from_secs(3600)));
        assert_eq!(hover.open_pane(), Some("%1"));
    }

    #[test]
    fn zero_delay_grows_on_the_first_motion() {
        let t = Instant::now();
        let mut hover = Hover::new(SidebarHover::Expand, Duration::ZERO, Some(LINGER));

        assert!(hover.pointer_over(Some("%1"), t));
        assert_eq!(hover.open_pane(), Some("%1"));
    }

    #[test]
    fn the_key_toggles_without_delay_or_linger() {
        let t = Instant::now();
        let mut hover = hover();

        assert!(hover.toggle("%1"));
        assert_eq!(hover.open_pane(), Some("%1"));
        assert_eq!(hover.deadline(), None);
        assert!(!hover.advance(t + LINGER * 10));
        assert_eq!(hover.open_pane(), Some("%1"));

        assert!(hover.toggle("%2"));
        assert_eq!(hover.open_pane(), Some("%2"));
        assert!(hover.toggle("%2"));
        assert_eq!(hover.open_pane(), None);
    }

    #[test]
    fn the_key_cancels_a_pending_rest() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%2"), t);

        hover.toggle("%1");
        assert!(!hover.advance(t + DELAY));
        assert_eq!(hover.open_pane(), Some("%1"));
    }

    #[test]
    fn a_rest_moved_onto_another_tile_starts_its_delay_over() {
        let t = Instant::now();
        let mut hover = hover();
        hover.pointer_over(Some("%1"), t);

        // The list moved under a still pointer: %2 is under it now.
        let moved = t + Duration::from_millis(250);
        hover.retarget(Some("%2"), moved);
        assert!(!hover.advance(t + DELAY));
        assert_eq!(hover.open_pane(), None);
        assert!(hover.advance(moved + DELAY));
        assert_eq!(hover.open_pane(), Some("%2"));

        // Still over the same tile: the rest keeps its time.
        hover.pointer_over(Some("%3"), t);
        hover.retarget(Some("%3"), moved);
        assert_eq!(hover.deadline(), Some(t + DELAY));
        // Nothing under it any more: no rest at all.
        hover.retarget(None, moved);
        assert_eq!(hover.pending_pane(), None);
    }

    #[test]
    fn off_ignores_the_pointer_and_the_key() {
        let t = Instant::now();
        let mut hover = Hover::new(SidebarHover::Off, Duration::ZERO, None);

        assert!(!hover.pointer_over(Some("%1"), t));
        assert!(!hover.toggle("%1"));
        assert_eq!(hover.open_pane(), None);
    }

    #[test]
    fn turning_hover_off_closes_the_open_tile() {
        let t = Instant::now();
        let mut hover = hover();
        hover.toggle("%1");
        hover.pointer_over(Some("%2"), t);

        hover.configure(SidebarHover::Off, DELAY, Some(LINGER));
        assert_eq!(hover.open_pane(), None);
        assert_eq!(hover.deadline(), None);
    }

    #[test]
    fn a_vanished_agent_takes_its_open_and_pending_tile_with_it() {
        let t = Instant::now();
        let mut hover = hover();
        hover.toggle("%1");
        hover.retain(|pane| pane != "%1");
        assert_eq!(hover.open_pane(), None);

        hover.pointer_over(Some("%2"), t);
        hover.retain(|pane| pane != "%2");
        assert_eq!(hover.deadline(), None);
    }
}
