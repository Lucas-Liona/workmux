//! Pinned agents: a group above every other row that `sort` leaves alone.
//!
//! A pin belongs to one window. While the multiplexer server that pinned it
//! runs, the window id says which, so a rename keeps the pin and a second
//! window of the same name does not share it. A restart starts window ids
//! over, so a pin also keeps its window's `session:window` name: the first
//! window of that name after a restart takes the pin, and from then on the
//! new id holds it. Pins live in settings.json, in the order they were pinned.

use std::collections::HashSet;

use anyhow::Result;
use tracing::warn;

use crate::multiplexer::AgentPane;
use crate::state::{GlobalSettings, SidebarPin};

/// Header of the pinned group.
pub const PINNED_LABEL: &str = "PINNED";

/// Header of the rows below the pinned group in an ungrouped list, which
/// otherwise would run on under the pinned header.
pub const UNPINNED_LABEL: &str = "LIVE";

/// The name a pin finds its window by after a restart. tmux forbids `:` in
/// session names, so the first `:` separates the two.
pub fn pin_key(agent: &AgentPane) -> String {
    format!("{}:{}", agent.session, agent.window_name)
}

/// The window an agent runs in, as pins name it while the server runs: its
/// window id, or its name where it has no id (a remote agent).
pub fn window_of(agent: &AgentPane) -> String {
    if agent.window_id.is_empty() {
        pin_key(agent)
    } else {
        agent.window_id.clone()
    }
}

/// The window id a pin holds in the running server, if it holds one.
fn bound<'a>(pin: &'a SidebarPin, boot_id: Option<&str>) -> Option<&'a str> {
    match (&pin.window_id, &pin.boot_id, boot_id) {
        (Some(window), Some(pinned_in), Some(running)) if pinned_in == running => {
            Some(window.as_str())
        }
        _ => None,
    }
}

/// The record that names `agent`'s window: its id and server where both are
/// known, and its name always.
pub fn record_of(agent: &AgentPane, boot_id: Option<&str>) -> SidebarPin {
    let bind = !agent.window_id.is_empty() && boot_id.is_some();
    SidebarPin {
        key: pin_key(agent),
        window_id: bind.then(|| agent.window_id.clone()),
        boot_id: boot_id.filter(|_| bind).map(str::to_string),
    }
}

/// Pin `agent`'s window at the end of `pins`, or unpin it. Returns whether it
/// is pinned now.
pub fn toggle(pins: &mut Vec<SidebarPin>, agent: &AgentPane, boot_id: Option<&str>) -> bool {
    let key = pin_key(agent);
    let window = (!agent.window_id.is_empty()).then(|| agent.window_id.clone());
    let before = pins.len();
    // Every copy: a hand-edited file can name a window twice. A pin bound to
    // another window of the same name is that window's.
    pins.retain(|pin| match bound(pin, boot_id) {
        Some(id) => Some(id) != window.as_deref(),
        None => pin.key != key,
    });
    if pins.len() != before {
        return false;
    }
    pins.push(record_of(agent, boot_id));
    true
}

/// The windows `pins` point at in the running server, in pin order. A pin
/// with no window there yet takes the first unpinned window of its name and
/// records that window's id; a pin whose window is still there takes its
/// window's current name. Returns whether any pin changed.
pub fn resolve(
    pins: &mut [SidebarPin],
    agents: &[AgentPane],
    boot_id: Option<&str>,
) -> (Vec<String>, bool) {
    let (found, changed) = resolve_each(pins, agents, boot_id);
    (found.into_iter().flatten().collect(), changed)
}

/// `resolve`, one answer per record: the window it names, or `None` when that
/// window is not running.
pub fn resolve_each(
    pins: &mut [SidebarPin],
    agents: &[AgentPane],
    boot_id: Option<&str>,
) -> (Vec<Option<String>>, bool) {
    let mut changed = false;
    let mut found: Vec<Option<String>> = vec![None; pins.len()];
    // Pins bound in this server go first, so a name match cannot take a
    // window a later pin holds by id. A bound pin whose window is gone stays
    // empty until a restart.
    for (pin, found) in pins.iter_mut().zip(found.iter_mut()) {
        let Some(id) = bound(pin, boot_id).map(str::to_string) else {
            continue;
        };
        if let Some(agent) = agents.iter().find(|agent| agent.window_id == id) {
            let key = pin_key(agent);
            if pin.key != key {
                pin.key = key;
                changed = true;
            }
            *found = Some(id);
        }
    }
    for index in 0..pins.len() {
        if bound(&pins[index], boot_id).is_some() {
            continue;
        }
        let first = agents
            .iter()
            .filter(|agent| pin_key(agent) == pins[index].key)
            .filter(|agent| {
                !found
                    .iter()
                    .flatten()
                    .any(|taken| *taken == window_of(agent))
            })
            .min_by_key(|agent| (agent.window_index, window_of(agent)));
        let Some(agent) = first else {
            continue;
        };
        if let Some(boot_id) = boot_id.filter(|_| !agent.window_id.is_empty()) {
            pins[index].window_id = Some(agent.window_id.clone());
            pins[index].boot_id = Some(boot_id.to_string());
            changed = true;
        }
        found[index] = Some(window_of(agent));
    }
    (found, changed)
}

/// Move the agents of pinned windows to the front, in pin order, and leave the
/// order of everything else as it was. Returns the pane ids that were pinned.
pub fn pin_to_top(agents: &mut [AgentPane], windows: &[String]) -> HashSet<String> {
    if windows.is_empty() {
        return HashSet::new();
    }
    // A stable sort on the pin's position alone: unpinned agents all share
    // `usize::MAX`, so they keep the order the configured sort gave them.
    agents.sort_by_cached_key(|agent| {
        let window = window_of(agent);
        windows
            .iter()
            .position(|pinned| *pinned == window)
            .unwrap_or(usize::MAX)
    });
    agents
        .iter()
        .filter(|agent| windows.contains(&window_of(agent)))
        .map(|agent| agent.pane_id.clone())
        .collect()
}

/// The pinned windows among `agents`, for the daemon's tick.
pub fn live(agents: &[AgentPane], boot_id: Option<&str>) -> Vec<String> {
    live_list(agents, boot_id, |settings| &mut settings.sidebar_pins)
}

/// The windows a saved list (pins, or the manual order) names among `agents`.
/// When a record finds its window by name or follows a rename, the result is
/// written back, under the settings lock and on the file as it is then.
pub fn live_list(
    agents: &[AgentPane],
    boot_id: Option<&str>,
    list: fn(&mut GlobalSettings) -> &mut Vec<SidebarPin>,
) -> Vec<String> {
    let Ok(store) = crate::state::StateStore::new() else {
        return Vec::new();
    };
    let mut settings = store.load_settings().unwrap_or_default();
    let (windows, changed) = resolve(list(&mut settings), agents, boot_id);
    if !changed {
        return windows;
    }
    store
        .update_settings(|settings| resolve(list(settings), agents, boot_id).0)
        .unwrap_or_else(|error| {
            warn!(%error, "failed to record where saved sidebar windows resolved");
            windows
        })
}

/// Flip one pin in settings.json, under the settings lock so two sidebars
/// toggling different agents do not drop each other's pin.
pub fn toggle_saved(agent: &AgentPane, boot_id: Option<&str>) -> Result<bool> {
    crate::state::StateStore::new()?
        .update_settings(|settings| toggle(&mut settings.sidebar_pins, agent, boot_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const BOOT: Option<&str> = Some("1700000000:42");
    const REBOOT: Option<&str> = Some("1700009999:77");

    fn agent(pane: &str, session: &str, window: &str) -> AgentPane {
        in_window(pane, "", session, window)
    }

    fn in_window(pane: &str, window_id: &str, session: &str, window: &str) -> AgentPane {
        AgentPane {
            session: session.to_string(),
            window_name: window.to_string(),
            pane_id: pane.to_string(),
            window_id: window_id.to_string(),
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

    fn keys(pins: &[SidebarPin]) -> Vec<&str> {
        pins.iter().map(|pin| pin.key.as_str()).collect()
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn toggle_appends_then_removes() {
        let mut pins = vec![SidebarPin::from("a:1")];
        assert!(toggle(&mut pins, &agent("%2", "b", "2"), None));
        assert_eq!(keys(&pins), ["a:1", "b:2"]);
        assert!(!toggle(&mut pins, &agent("%1", "a", "1"), None));
        assert_eq!(keys(&pins), ["b:2"]);
    }

    #[test]
    fn unpinning_removes_every_copy_of_a_pin() {
        // A hand-edited file can name a window twice.
        let mut pins: Vec<SidebarPin> = vec!["a:1".into(), "b:2".into(), "a:1".into()];
        assert!(!toggle(&mut pins, &agent("%1", "a", "1"), None));
        assert_eq!(keys(&pins), ["b:2"]);
    }

    #[test]
    fn a_pin_records_its_window_id_and_server() {
        let mut pins = Vec::new();
        assert!(toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), BOOT));
        assert_eq!(pins[0].window_id.as_deref(), Some("@1"));
        assert_eq!(pins[0].boot_id.as_deref(), BOOT);
    }

    #[test]
    fn two_windows_of_one_name_are_two_pins() {
        let first = in_window("%1", "@1", "s", "zsh");
        let second = in_window("%2", "@2", "s", "zsh");
        let mut pins = Vec::new();
        toggle(&mut pins, &first, BOOT);
        let agents = [first.clone(), second.clone()];
        assert_eq!(resolve(&mut pins, &agents, BOOT).0, ["@1"]);
        // Pinning the second adds a pin rather than unpinning the first.
        assert!(toggle(&mut pins, &second, BOOT));
        assert_eq!(resolve(&mut pins, &agents, BOOT).0, ["@1", "@2"]);
        // And unpinning the first leaves the second pinned.
        assert!(!toggle(&mut pins, &first, BOOT));
        assert_eq!(resolve(&mut pins, &agents, BOOT).0, ["@2"]);
    }

    #[test]
    fn a_dead_pin_does_not_take_a_new_window_of_its_name() {
        let mut pins = Vec::new();
        toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), BOOT);
        // @1 is killed; a new window gets the same name.
        let agents = [in_window("%9", "@9", "s", "zsh")];
        assert_eq!(resolve(&mut pins, &agents, BOOT), (Vec::new(), false));
    }

    #[test]
    fn a_rename_keeps_the_pin_and_the_pin_learns_the_new_name() {
        let mut pins = Vec::new();
        toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), BOOT);
        let renamed = in_window("%1", "@1", "s", "zsh-opus");
        assert_eq!(
            resolve(&mut pins, std::slice::from_ref(&renamed), BOOT),
            (strings(&["@1"]), true)
        );
        assert_eq!(keys(&pins), ["s:zsh-opus"]);
        // Nothing left to change on the next tick.
        assert_eq!(
            resolve(&mut pins, std::slice::from_ref(&renamed), BOOT),
            (strings(&["@1"]), false)
        );
        // And `p` on the renamed window unpins it rather than adding a second pin.
        assert!(!toggle(&mut pins, &renamed, BOOT));
        assert!(pins.is_empty());
    }

    #[test]
    fn after_a_restart_the_name_finds_the_first_window_once() {
        let mut pins = Vec::new();
        toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), BOOT);
        // New server: ids start over and two windows carry the name.
        let agents = [
            in_window("%4", "@4", "s", "zsh"),
            in_window("%5", "@5", "s", "zsh"),
        ];
        assert_eq!(
            resolve(&mut pins, &agents, REBOOT),
            (strings(&["@4"]), true)
        );
        assert_eq!(pins[0].window_id.as_deref(), Some("@4"));
        assert_eq!(pins[0].boot_id.as_deref(), REBOOT);
        // From then on the id holds it: when @4 dies, @5 does not inherit it.
        assert_eq!(
            resolve(&mut pins, &agents[1..], REBOOT),
            (Vec::new(), false)
        );
    }

    #[test]
    fn two_pins_of_one_name_find_two_windows_after_a_restart() {
        let mut pins = Vec::new();
        toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), BOOT);
        toggle(&mut pins, &in_window("%2", "@2", "s", "zsh"), BOOT);
        let agents = [
            in_window("%4", "@4", "s", "zsh"),
            in_window("%5", "@5", "s", "zsh"),
        ];
        assert_eq!(resolve(&mut pins, &agents, REBOOT).0, ["@4", "@5"]);
    }

    #[test]
    fn a_pin_saved_by_name_alone_is_found_and_bound() {
        // settings.json written before pins kept window ids.
        let mut pins = vec![SidebarPin::from("s:zsh")];
        let agents = [
            in_window("%4", "@4", "s", "zsh"),
            in_window("%5", "@5", "s", "zsh"),
        ];
        assert_eq!(resolve(&mut pins, &agents, BOOT), (strings(&["@4"]), true));
        assert_eq!(pins[0].window_id.as_deref(), Some("@4"));
    }

    #[test]
    fn without_a_server_id_a_pin_goes_by_name_and_records_nothing() {
        let mut pins = Vec::new();
        toggle(&mut pins, &in_window("%1", "@1", "s", "zsh"), None);
        assert_eq!(pins, [SidebarPin::from("s:zsh")]);
        let agents = [
            in_window("%1", "@1", "s", "zsh"),
            in_window("%2", "@2", "s", "zsh"),
        ];
        assert_eq!(resolve(&mut pins, &agents, None), (strings(&["@1"]), false));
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
        let pinned = pin_to_top(&mut agents, &strings(&["s:four", "s:two"]));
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
        pin_to_top(&mut agents, &strings(&["s:split"]));
        assert_eq!(panes(&agents), ["%1", "%3", "%2"]);
    }

    #[test]
    fn a_pin_with_no_agent_changes_nothing() {
        let mut agents = vec![agent("%1", "s", "one"), agent("%2", "s", "two")];
        let pinned = pin_to_top(&mut agents, &strings(&["gone:away"]));
        assert_eq!(panes(&agents), ["%1", "%2"]);
        assert!(pinned.is_empty());
    }
}
