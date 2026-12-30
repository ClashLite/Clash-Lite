//! A card imported from a client with an implicit primary selector needs
//! the same selector again after fetching fresh node-only YAML.
use super::{Result, Routes, valid_field};
use crate::i18n::t;
use serde_yaml::Value;

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ImportedSelector {
    pub(crate) name: String,
    pub(crate) generated: bool,
    pub(crate) member: Option<String>,
}

impl ImportedSelector {
    /// Add only the local parts. Never overwrite rules, members or a selector
    /// that the provider has started supplying in the meantime.
    pub(crate) fn apply(&self, yaml: &mut Value) -> Result<()> {
        let invalid = t().core.invalid_yaml;
        if !yaml.is_mapping() || (self.generated && !valid_field(&self.name)) {
            return Err(invalid);
        }
        let exists = yaml["proxy-groups"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|g| g["name"].as_str() == Some(&self.name));
        if !exists {
            if !self.generated {
                return Err(t().routing.missing_target);
            }
            let nodes = yaml["proxies"].as_sequence().ok_or(invalid)?;
            let names = nodes
                .iter()
                .map(|p| p["name"].as_str().ok_or(invalid))
                .collect::<Result<Vec<_>>>()?;
            if names.is_empty() {
                return Err(t().routing.group_members);
            }
            if names.contains(&self.name.as_str()) {
                return Err(t().core.duplicate_target);
            }
            let group = serde_yaml::to_value(serde_json::json!({
                "type": "select", "name": self.name, "proxies": names,
            }))
            .map_err(|_| invalid)?;
            if yaml.get("proxy-groups").is_none() {
                yaml["proxy-groups"] = Value::Sequence(Vec::new());
            }
            yaml["proxy-groups"]
                .as_sequence_mut()
                .ok_or(invalid)?
                .push(group);
        }
        let group = yaml["proxy-groups"]
            .as_sequence_mut()
            .ok_or(invalid)?
            .iter_mut()
            .find(|g| g["name"].as_str() == Some(&self.name))
            .ok_or(invalid)?;
        if group["type"].as_str() != Some("select") {
            return Err(t().routing.group_members);
        }
        if let Some(member) = &self.member {
            let names = group["proxies"].as_sequence_mut().ok_or(invalid)?;
            if !names.iter().any(|n| n.as_str() == Some(member)) {
                names.push(member.as_str().into());
            }
        }
        if self.generated
            && yaml
                .get("rules")
                .is_none_or(|v| v.as_sequence().is_some_and(Vec::is_empty))
        {
            yaml["rules"] = Value::Sequence(vec![format!("MATCH,{}", self.name).into()]);
        }
        Ok(())
    }
}

impl Routes {
    pub(crate) fn refresh_selector(&self, text: String) -> Result<String> {
        let Some(selector) = &self.imported_selector else {
            return Ok(text);
        };
        let invalid = t().core.invalid_yaml;
        let mut yaml: Value = serde_yaml::from_str(&text).map_err(|_| invalid)?;
        yaml.apply_merge().map_err(|_| invalid)?;
        selector.apply(&mut yaml)?;
        serde_yaml::to_string(&yaml).map_err(|_| invalid)
    }
}
