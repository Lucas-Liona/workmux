//! A manual order for sidebar rows, set with `J`/`K` or a drag.
//!
//! Like pins, the order names `session:window` (see `pins::pin_key`) and lives
//! in settings.json, so it survives a restart. It orders the rows below the
//! pinned group; the pinned group's own order is the pin list. Agents the order
//! does not name (new ones) follow the ones it does, in `sort` order. `=`
//! clears it and `sort` decides again.

use anyhow::Result;

/// Keys in first-seen order, so the panes of one window count once.
pub fn dedup_keys(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    keys.into_iter()
        .filter(|key| seen.insert(key.clone()))
        .collect()
}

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

/// The order to save: what is on screen, then saved keys whose windows are not
/// running, so a window that comes back keeps a place.
pub fn with_absent(mut shown: Vec<String>, saved: &[String]) -> Vec<String> {
    let absent: Vec<String> = saved
        .iter()
        .filter(|key| !shown.contains(key))
        .cloned()
        .collect();
    shown.extend(absent);
    shown
}

/// The manual order settings.json keeps.
pub fn saved() -> Vec<String> {
    crate::state::StateStore::new()
        .and_then(|store| store.load_settings())
        .map(|settings| settings.sidebar_order)
        .unwrap_or_default()
}

/// Write both lists a move can change, in one locked read-modify-write.
pub fn save(pins: Option<Vec<String>>, order: Option<Vec<String>>) -> Result<()> {
    crate::state::StateStore::new()?.update_settings(|settings| {
        if let Some(pins) = pins {
            // A pin that stays keeps the window it holds.
            let held = std::mem::take(&mut settings.sidebar_pins);
            settings.sidebar_pins = pins
                .into_iter()
                .map(|key| {
                    held.iter()
                        .find(|pin| pin.key == key)
                        .cloned()
                        .unwrap_or_else(|| key.into())
                })
                .collect();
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
    fn panes_of_one_window_count_once() {
        assert_eq!(
            dedup_keys(keys(&["s:a", "s:b", "s:a", "s:c"])),
            ["s:a", "s:b", "s:c"]
        );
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

    #[test]
    fn absent_windows_keep_their_saved_place_at_the_end() {
        assert_eq!(
            with_absent(keys(&["b", "a"]), &keys(&["a", "gone", "b"])),
            ["b", "a", "gone"]
        );
    }
}
