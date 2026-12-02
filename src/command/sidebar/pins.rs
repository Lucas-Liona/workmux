//! Pinned agents: a group above every other row that `sort` leaves alone.
//!
//! Pins are kept in settings.json, keyed by session and window name rather
//! than pane id, so they survive a multiplexer restart that hands out new pane
//! ids. Their order is the order they were pinned in.

use std::collections::HashSet;

use anyhow::Result;

use crate::multiplexer::AgentPane;

/// Header of the pinned group.
pub const PINNED_LABEL: &str = "PINNED";

/// Header of the rows below the pinned group in an ungrouped list, which
/// otherwise would run on under the pinned header.
pub const UNPINNED_LABEL: &str = "LIVE";

/// What a pin remembers an agent by. tmux forbids `:` in session names, so the
/// first `:` separates the two.
pub fn pin_key(agent: &AgentPane) -> String {
    format!("{}:{}", agent.session, agent.window_name)
}

/// Pin `key` at the end of `pins`, or unpin it. Returns whether it is pinned now.
pub fn toggle(pins: &mut Vec<String>, key: &str) -> bool {
    if pins.iter().any(|pin| pin == key) {
        // Every copy: a hand-edited file can name a window twice.
        pins.retain(|pin| pin != key);
        false
    } else {
        pins.push(key.to_string());
        true
    }
}

/// Move pinned agents to the front, in pin order, and leave the order of
/// everything else as it was. Returns the pane ids that were pinned.
pub fn pin_to_top(agents: &mut [AgentPane], pins: &[String]) -> HashSet<String> {
    if pins.is_empty() {
        return HashSet::new();
    }
    // A stable sort on the pin's position alone: unpinned agents all share
    // `usize::MAX`, so they keep the order the configured sort gave them.
    agents.sort_by_cached_key(|agent| {
        let key = pin_key(agent);
        pins.iter()
            .position(|pin| *pin == key)
            .unwrap_or(usize::MAX)
    });
    agents
        .iter()
        .filter(|agent| pins.contains(&pin_key(agent)))
        .map(|agent| agent.pane_id.clone())
        .collect()
}

/// The pins settings.json keeps.
pub fn saved() -> Vec<String> {
    crate::state::StateStore::new()
        .and_then(|store| store.load_settings())
        .map(|settings| settings.sidebar_pins)
        .unwrap_or_default()
}

/// Flip one pin in settings.json, under the settings lock so two sidebars
/// toggling different agents do not drop each other's pin.
pub fn toggle_saved(key: &str) -> Result<bool> {
    crate::state::StateStore::new()?
        .update_settings(|settings| toggle(&mut settings.sidebar_pins, key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn agent(pane: &str, session: &str, window: &str) -> AgentPane {
        AgentPane {
            session: session.to_string(),
            window_name: window.to_string(),
            pane_id: pane.to_string(),
            window_id: String::new(),
            window_index: None,
            path: PathBuf::from("/tmp/project"),
            pane_title: None,
            status: None,
            status_ts: None,
            activity_ts: None,
            updated_ts: None,
            window_cmd: None,
            agent_command: None,
            agent_kind: None,
            prompt: None,
            remote: None,
        }
    }

    fn panes(agents: &[AgentPane]) -> Vec<&str> {
        agents.iter().map(|a| a.pane_id.as_str()).collect()
    }

    #[test]
    fn a_pin_names_the_session_and_window_not_the_pane() {
        assert_eq!(pin_key(&agent("%7", "main", "wm-auth")), "main:wm-auth");
        // A restart gives the same window a new pane id: still the same pin.
        assert_eq!(
            pin_key(&agent("%7", "main", "wm-auth")),
            pin_key(&agent("%42", "main", "wm-auth"))
        );
    }

    #[test]
    fn toggle_appends_then_removes() {
        let mut pins = vec!["a:1".to_string()];
        assert!(toggle(&mut pins, "b:2"));
        assert_eq!(pins, ["a:1", "b:2"]);
        assert!(!toggle(&mut pins, "a:1"));
        assert_eq!(pins, ["b:2"]);
    }

    #[test]
    fn unpinning_removes_every_copy_of_a_pin() {
        // A hand-edited file can name a window twice.
        let mut pins = vec!["a:1".to_string(), "b:2".to_string(), "a:1".to_string()];
        assert!(!toggle(&mut pins, "a:1"));
        assert_eq!(pins, ["b:2"]);
    }

    #[test]
    fn pinned_agents_lead_in_pin_order_and_the_rest_keep_theirs() {
        let mut agents = vec![
            agent("%1", "s", "one"),
            agent("%2", "s", "two"),
            agent("%3", "s", "three"),
            agent("%4", "s", "four"),
        ];
        // Pinned last-first: pin order wins over the order the sort produced.
        let pins = vec!["s:four".to_string(), "s:two".to_string()];
        let pinned = pin_to_top(&mut agents, &pins);
        assert_eq!(panes(&agents), ["%4", "%2", "%1", "%3"]);
        assert_eq!(pinned, HashSet::from(["%4".to_string(), "%2".to_string()]));
    }

    #[test]
    fn panes_of_one_pinned_window_stay_together_in_sorted_order() {
        let mut agents = vec![
            agent("%1", "s", "split"),
            agent("%2", "s", "other"),
            agent("%3", "s", "split"),
        ];
        pin_to_top(&mut agents, &["s:split".to_string()]);
        assert_eq!(panes(&agents), ["%1", "%3", "%2"]);
    }

    #[test]
    fn a_pin_with_no_agent_changes_nothing() {
        let mut agents = vec![agent("%1", "s", "one"), agent("%2", "s", "two")];
        let pinned = pin_to_top(&mut agents, &["gone:away".to_string()]);
        assert_eq!(panes(&agents), ["%1", "%2"]);
        assert!(pinned.is_empty());
    }
}
