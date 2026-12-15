mod action_event;
mod actions;
mod key_resolver;
mod layout_map;
mod trie;

pub use action_event::ActionEvent;
use crossterm::event::{KeyCode, KeyModifiers};
pub use key_resolver::KeyResolver;

use crate::config::keys::Key;

/// A key typed on a non-Latin layout (ض, й, ש ...) as the US-QWERTY key on
/// the same physical position and level, or `None` when the key is ASCII or
/// no layout puts it on the main block. Used as a fallback in Normal mode so
/// keybinds work whatever keyboard layout is active.
pub fn to_us_layout(key: Key) -> Option<Key> {
    let KeyCode::Char(c) = key.key else { return None };
    if c.is_ascii() {
        return None;
    }
    let i = layout_map::LAYOUT_TO_US.binary_search_by_key(&c, |&(from, _)| from).ok()?;
    let us = layout_map::LAYOUT_TO_US[i].1;
    let mut modifiers = key.modifiers;
    // same convention as Key::from(KeyEvent): uppercase letters carry SHIFT,
    // shifted symbols ('?', '!') do not
    if us.is_ascii_uppercase() {
        modifiers.insert(KeyModifiers::SHIFT);
    } else {
        modifiers.remove(KeyModifiers::SHIFT);
    }
    Some(Key { key: KeyCode::Char(us), modifiers })
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    fn k(c: char, m: KeyModifiers) -> Key {
        Key { key: KeyCode::Char(c), modifiers: m }
    }

    #[test]
    fn table_is_sorted_for_binary_search() {
        assert!(layout_map::LAYOUT_TO_US.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn maps_keys_of_other_layouts_to_us_positions() {
        assert_eq!(to_us_layout(k('ض', KeyModifiers::NONE)), Some(k('q', KeyModifiers::NONE)));
        assert_eq!(to_us_layout(k('ش', KeyModifiers::NONE)), Some(k('a', KeyModifiers::NONE)));
        assert_eq!(
            to_us_layout(k('\u{64e}', KeyModifiers::NONE)),
            Some(k('Q', KeyModifiers::SHIFT))
        );
        assert_eq!(
            to_us_layout(k('ض', KeyModifiers::CONTROL)),
            Some(k('q', KeyModifiers::CONTROL))
        );
        assert_eq!(to_us_layout(k('й', KeyModifiers::NONE)), Some(k('q', KeyModifiers::NONE)));
        assert_eq!(to_us_layout(k('ש', KeyModifiers::NONE)), Some(k('a', KeyModifiers::NONE)));
        assert_eq!(to_us_layout(k('٣', KeyModifiers::NONE)), Some(k('3', KeyModifiers::NONE)));
        assert_eq!(to_us_layout(k('q', KeyModifiers::NONE)), None);
    }
}
