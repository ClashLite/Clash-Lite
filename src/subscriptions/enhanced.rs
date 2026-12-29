//! An extension preview is the only way to create a derived subscription.
//! Refresh can replace an existing copy, but cannot adopt it, duplicate it,
//! or cause a second catalog operation which races a later selection.
use super::*;
use crate::features::enhance::runtime;
use std::collections::HashMap;

pub(crate) struct Binding {
    source: u64,
    previous: PathBuf,
    copy: u64,
    version: u64,
}

impl Catalog {
    pub(crate) fn enhanced_bindings(&self) -> Vec<Binding> {
        let sources: HashMap<_, _> = self.items.iter().map(|p| (p.id, p)).collect();
        let mut bindings = Vec::new();
        for copy in &self.items {
            let Some((key, _)) = &copy.draft else {
                continue;
            };
            let Some(id) = key
                .strip_prefix("enhanced:native-")
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            let Some(source) = sources.get(&id) else {
                continue;
            };
            if source
                .draft
                .as_ref()
                .is_some_and(|(k, _)| k.starts_with("enhanced:"))
            {
                continue;
            }
            bindings.push(Binding {
                source: id,
                previous: source.path.clone(),
                copy: copy.id,
                version: runtime::panel_revision(),
            });
        }
        bindings
    }

    pub(crate) fn refresh_copies(&mut self, bindings: Vec<Binding>, dir: &Path, exe: &Path) {
        self.copy_warning = false;
        for binding in bindings {
            if self.refresh_copy(binding, dir, exe).is_err() {
                self.copy_warning = true;
            }
        }
    }

    fn refresh_copy(&mut self, binding: Binding, dir: &Path, exe: &Path) -> Result<()> {
        let Some(source) = self.items.iter().find(|p| p.id == binding.source) else {
            return Ok(());
        };
        // Adopted snapshots are immutable. Renames, reordering, no-op responses,
        // settings changes and selections must neither rerun JS nor switch cards.
        if source.path == binding.previous {
            return Ok(());
        }
        let Some(copy) = self.items.iter().find(|p| p.id == binding.copy) else {
            return Ok(());
        };
        let Some((key, digest)) = &copy.draft else {
            return Ok(());
        };
        let id = format!("native-{}", source.id);
        if key != &format!("enhanced:{id}") {
            return Ok(());
        }
        let tree =
            serde_yaml::from_str(&read_snapshot(&source.path)?).map_err(|_| t().studio.stale)?;
        let Some(draft) =
            runtime::refreshed_copy(&id, source.updated, &tree, &copy.name, binding.version)
                .map_err(|_| t().studio.stale)?
        else {
            return Ok(());
        };
        if &draft.digest == digest && read_snapshot(&copy.path).is_ok_and(|s| s == draft.yaml) {
            return Ok(());
        }
        self.store_draft(draft, dir, exe, Some(binding.version))
    }
}
