//! Global shortcuts via `cpui_desktop::GlobalShortcuts`, driven by the
//! saved `ShortcutBindings`. Registration failures (taken/unsupported) are
//! ignored: the shortcut simply stays unbound, matching the NSH behavior
//! of never blocking startup on the shortcut backend.

use clashlite::preferences::{Preferences, ShortcutAction};
use cpui::{Shortcut, Waker};

#[derive(Default)]
pub struct ShortcutsState {
    inner: Option<cpui_desktop::GlobalShortcuts>,
    registered: Vec<(Shortcut, ShortcutAction)>,
    key: String,
}

impl ShortcutsState {
    pub fn is_some(&self) -> bool {
        self.inner.is_some()
    }

    /// Converts a stored binding (`ctrl+alt+c`) to cpui's parser form.
    pub fn parse_binding(raw: &str) -> Option<Shortcut> {
        let raw = raw.trim().to_ascii_lowercase();
        if raw.is_empty() {
            return None;
        }
        let joined = raw.replace('+', "-");
        Shortcut::parse(&joined)
    }

    pub fn sync(&mut self, prefs: &Preferences, waker: &Waker) {
        let key = format!("{}|{:?}", prefs.global_shortcuts, prefs.shortcuts);
        if key == self.key && self.inner.is_some() {
            return;
        }
        self.key = key;
        if self.inner.is_none() {
            match cpui_desktop::GlobalShortcuts::new("app.clashlite.desktop") {
                Ok(shortcuts) => {
                    shortcuts.wake_with(waker.clone());
                    self.inner = Some(shortcuts);
                }
                Err(_) => return,
            }
        }
        let Some(inner) = self.inner.as_ref() else {
            return;
        };
        for (shortcut, _) in self.registered.drain(..) {
            inner.unregister(shortcut);
        }
        if !prefs.global_shortcuts {
            return;
        }
        for action in ShortcutAction::ALL {
            let key = prefs.shortcuts.get(action);
            let raw = key.as_str();
            if let Some(shortcut) = Self::parse_binding(raw) {
                let label = action.id();
                if inner.register(shortcut, label).is_ok() {
                    self.registered.push((shortcut, action));
                }
            }
        }
    }

    /// Drains press events into the actions they triggered.
    pub fn take_actions(&mut self) -> Vec<ShortcutAction> {
        let Some(inner) = self.inner.as_ref() else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        for event in inner.events() {
            if let cpui_desktop::Event::Pressed(shortcut) = event
                && let Some((_, action)) = self.registered.iter().find(|(s, _)| *s == shortcut)
            {
                actions.push(*action);
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_parser_accepts_stored_form() {
        assert!(ShortcutsState::parse_binding("ctrl+alt+c").is_some());
        assert!(ShortcutsState::parse_binding("").is_none());
        let _ = ShortcutsState::parse_binding("ctrl+alt+shift+x");
    }
}
