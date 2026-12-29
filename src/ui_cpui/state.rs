//! All CPUI page/dialog draft state in one struct, so Wave 2 page modules
//! read/write `app.drafts` without touching `mod.rs` or the shell.

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Drafts {
    // Search/filter text per page.
    pub home_search: String,
    pub groups_search: String,
    pub groups_region: String,
    pub links_search: String,
    pub links_protocol: String,
    pub rules_search: String,
    pub rules_type: String,
    pub logs_search: String,
    pub logs_level: usize,
    pub probes_search: String,
    pub settings_search: String,
    pub custom_search: String,

    // Selection state.
    pub selected_subscription: Option<u64>,
    pub selected_group: String,
    pub selected_rule: usize,
    pub selected_flow: Option<String>,
    pub checked_flows: Vec<String>,

    // Library editor.
    pub subscription_name: String,
    pub subscription_url: String,
    pub subscription_masked: bool,

    // Settings network/security drafts.
    pub bypass_text: String,
    pub port_text: String,
    pub dns_mode: usize,
    pub dns_nameserver_text: String,
    pub dns_fallback_text: String,
    pub dns_policy_text: String,
    pub dns_fake_ip_filter_text: String,
    pub accent_hex_text: String,
    pub ui_engine_index: usize,
    pub shortcut_texts: HashMap<String, String>,

    // Custom nodes/groups/chain editor.
    pub custom_name: String,
    pub custom_yaml_text: String,
    pub chain_text: String,

    // Enhance/feature editors.
    pub enhance_script_text: String,
    pub enhance_yaml_text: String,
    pub tun_exclude_routes_text: String,

    // Dialogs: `Some(kind)` while that dialog kind is open.
    pub dialog: Option<String>,
    pub confirm_message: Option<String>,
    pub migration_preview_open: bool,

    // Misc transient form state.
    pub rules_paused: bool,
    pub logs_paused: bool,
    pub flows_paused: bool,
}

impl Drafts {
    pub fn open_dialog(&mut self, kind: &str) {
        self.dialog = Some(kind.to_owned());
    }
    pub fn close_dialog(&mut self) {
        self.dialog = None;
        self.confirm_message = None;
    }
    pub fn dialog_open(&self, kind: &str) -> bool {
        self.dialog.as_deref() == Some(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_open_close_cycle() {
        let mut drafts = Drafts::default();
        assert!(!drafts.dialog_open("editor"));
        drafts.open_dialog("editor");
        assert!(drafts.dialog_open("editor"));
        drafts.confirm_message = Some("sure?".into());
        drafts.close_dialog();
        assert!(!drafts.dialog_open("editor"));
        assert!(drafts.confirm_message.is_none());
    }
}
