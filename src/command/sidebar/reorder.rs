//! A manual order for sidebar rows, set with `J`/`K` or a drag.
//!
//! The order is a list of window records like pins (see `pins`): a window id
//! while the server runs, the `session:window` name after a restart. It lives
//! in settings.json and orders the rows below the pinned group; the pinned
//! group's own order is the pin list. Agents the order does not name (new
//! ones) follow the ones it does, in `sort` order. `=` clears it and `sort`
//! decides again.

use anyhow::Result;

use crate::multiplexer::AgentPane;
use crate::state::SidebarPin;

/// Move `source` so it sits just before `before`, or last when `before` is
/// `None`. Returns whether the list changed.
pub fn move_before(list: &mut Vec<String>, source: &str, before: Option<&str>) -> bool {
    if before == Some(source) {
        return false;
    }
    let previous = list.clone();
    list.retain(|key| key != source);
    let at = before
        .and_then(|before| list.iter().position(|key| key == before))
        .unwrap_or(list.len());
    list.insert(at, source.to_string());
    *list != previous
}

/// The ordered windows among `agents`, for the daemon's tick.
pub fn live(agents: &[AgentPane], boot_id: Option<&str>) -> Vec<String> {
    super::pins::live_list(agents, boot_id, |settings| &mut settings.sidebar_order)
}

/// Write both lists a move can change, in one locked read-modify-write.
pub fn save(pins: Option<Vec<SidebarPin>>, order: Option<Vec<SidebarPin>>) -> Result<()> {
    crate::state::StateStore::new()?.update_settings(|settings| {
        if let Some(pins) = pins {
            settings.sidebar_pins = pins;
        }
        if let Some(order) = order {
            settings.sidebar_order = order;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|key| (*key).to_string()).collect()
    }

    #[test]
    fn move_before_places_the_source_and_reports_a_change() {
        let mut list = keys(&["a", "b", "c", "d"]);
        assert!(move_before(&mut list, "d", Some("b")));
        assert_eq!(list, ["a", "d", "b", "c"]);
        assert!(move_before(&mut list, "a", None));
        assert_eq!(list, ["d", "b", "c", "a"]);
        // Already there: before its own successor, or before itself.
        assert!(!move_before(&mut list, "b", Some("c")));
        assert!(!move_before(&mut list, "b", Some("b")));
        assert_eq!(list, ["d", "b", "c", "a"]);
    }

    #[test]
    fn move_before_inserts_a_key_it_did_not_hold() {
        let mut list = keys(&["a", "b"]);
        assert!(move_before(&mut list, "new", Some("b")));
        assert_eq!(list, ["a", "new", "b"]);
    }
}
