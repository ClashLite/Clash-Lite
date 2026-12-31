//! A VPN selection can have 1,024 long Android package names. Exchange
//! bounded pages and only persist the complete, ordered selection once.
use super::{PAGE_SIZE, Result, page};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const MAX_PACKAGES: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chunk {
    pub enabled: bool,
    pub include: bool,
    pub revision: String,
    pub repairing: bool,
    pub total: usize,
    pub offset: usize,
    pub token: Option<u64>,
    pub packages: Vec<String>,
}

#[derive(Default)]
pub(super) struct Buffer {
    next: u64,
    staged: Option<Chunk>,
}

pub(super) enum Step {
    More(Value),
    Complete(Chunk),
}

impl Buffer {
    fn accept(&mut self, mut part: Chunk, revision: &str, invalid: bool) -> Result<Step> {
        if revision != part.revision || invalid != part.repairing {
            return Err("scope_changed");
        }
        if part.total > MAX_PACKAGES
            || part.packages.len() > PAGE_SIZE
            || (part.total != 0 && part.packages.is_empty())
            || part.offset > part.total
            || part.packages.len() > part.total - part.offset
            || part
                .packages
                .iter()
                .any(|name| name.is_empty() || name.len() > 255)
        {
            return Err("invalid");
        }
        if part.offset == 0 {
            if part.token.is_some() {
                return Err("scope_changed");
            }
            self.staged = None;
            self.next = self.next.wrapping_add(1).max(1);
        } else {
            if part.token != Some(self.next) {
                return Err("scope_changed");
            }
            let mut staged = self.staged.take().ok_or("scope_changed")?;
            if staged.revision != part.revision
                || staged.enabled != part.enabled
                || staged.include != part.include
                || staged.total != part.total
                || staged.packages.len() != part.offset
                || staged.repairing != part.repairing
            {
                return Err("scope_changed");
            }
            staged.packages.append(&mut part.packages);
            part = staged;
        }
        let count = part.packages.len();
        if count == part.total {
            // Duplicate or reordered identifiers mean client and service
            // disagree about which pages the user actually reviewed.
            if part.packages.windows(2).any(|p| p[0] >= p[1]) {
                return Err("scope_changed");
            }
            return Ok(Step::Complete(part));
        }
        self.staged = Some(part);
        Ok(Step::More(
            json!({"token":self.next,"offset":count,"accepted":false}),
        ))
    }
}

// Omit package names and the selection fingerprint from settings previews.
fn selection(
    enabled: bool,
    include: bool,
    packages: &[String],
    invalid: bool,
    offset: Option<usize>,
) -> Value {
    let mut data =
        json!({"enabled":enabled,"include":include,"invalid":invalid,"count":packages.len()});
    if let Some(offset) = offset {
        data["packages"] = page(packages.iter(), offset)["rows"].take();
        data["revision"] = version(enabled, include, packages, invalid).into();
    }
    data
}

// A same-process change detector, never a persistent or security token.
fn version(enabled: bool, include: bool, packages: &[String], invalid: bool) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (enabled, include, packages, invalid).hash(&mut hash);
    format!("{:016x}", hash.finish())
}

#[cfg(target_os = "android")]
mod device {
    use super::*;
    use clashlite::{
        platform::android::{self, AndroidVpnSettings},
        service::Status,
    };
    use std::path::Path;
    use std::sync::Mutex;
    static TRANSFER: Mutex<Buffer> = Mutex::new(Buffer {
        next: 0,
        staged: None,
    });

    pub(crate) fn release() {
        TRANSFER.lock().expect("scope").staged = None;
    }
    fn read(dir: &Path) -> Result<(AndroidVpnSettings, bool)> {
        match android::read_vpn_settings(dir) {
            Ok(current) => Ok((current, false)),
            Err("scope_invalid") => Ok((android::blocked_vpn_settings(), true)),
            Err(e) => Err(e),
        }
    }
    fn stamp(cfg: &AndroidVpnSettings, invalid: bool) -> String {
        version(
            cfg.per_app_enable,
            cfg.per_app_whitelist,
            &cfg.per_app_packages,
            invalid,
        )
    }
    pub(in crate::api) fn load(summary: bool, offset: usize) -> Result<Value> {
        let (config, invalid) = read(android::data_dir().ok_or("storage")?)?;
        let mut settings = selection(
            config.per_app_enable,
            config.per_app_whitelist,
            &config.per_app_packages,
            invalid,
            (!summary).then_some(offset),
        );
        settings["mtu"] = config.clamped_mtu().into();
        settings["boot"] = config.auto_connect_boot.into();
        Ok(settings)
    }
    pub(in crate::api) fn save(status: &Status, chunk: Chunk) -> Result<Value> {
        if status.network.tun() || status.tun_authorizing {
            release();
            return Err("busy");
        }
        let dir = android::data_dir().ok_or("storage")?;
        let (mut config, invalid) = read(dir)?;
        let part =
            TRANSFER
                .lock()
                .expect("scope")
                .accept(chunk, &stamp(&config, invalid), invalid)?;
        let full = match part {
            Step::More(data) => return Ok(data),
            Step::Complete(full) => full,
        };
        config.apply_app_scope(full.enabled, full.include, full.packages, None)?;
        android::save_vpn_settings(dir, &config).map_err(|_| "storage")?;
        Ok(
            json!({"accepted":true,"revision":stamp(&config,false),"count":config.per_app_packages.len()}),
        )
    }
}
#[cfg(target_os = "android")]
pub(crate) use device::release;
#[cfg(target_os = "android")]
pub(super) use device::{load, save};

#[cfg(test)]
mod tests;
