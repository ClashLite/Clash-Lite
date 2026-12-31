//! Bounded screenfuls of an explicitly opened local profile. Paths, the original
//! hash and unsaved edits stay in the VPN process. Saving is still a normal
//! subscription operation, with Concord validation, rollback and history.
use super::{Message, Operation, Result, Status, card, projected_page, send};
use clashlite::{
    session,
    subscriptions::{document, file_hash, read_snapshot},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering},
};

// A byte can expand to six bytes of escaped JSON. Leave room for metadata.
const CHUNK: usize = 6 * 1024;
const EDIT: usize = 8 * 1024;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Open {},
    History {
        version: String,
    },
    Effective {},
    Page {
        token: u64,
        index: usize,
    },
    Edit {
        token: u64,
        index: usize,
        text: String,
    },
    Find {
        token: u64,
        index: usize,
        query: String,
        #[serde(default)]
        after: usize,
    },
    Compare {
        token: u64,
        offset: usize,
    },
    Save {
        token: u64,
        name: Option<String>,
    },
    Verify {
        token: u64,
    },
    Close {
        token: u64,
    },
}

#[derive(Clone)]
struct Part {
    start: usize,
    end: usize,
    replacement: Option<Arc<str>>,
}

#[derive(Clone)]
struct Draft {
    profile: u64,
    original: String,
    crlf: bool,
    source: PathBuf,
    preview: Option<u64>,
    body: Arc<str>,
    parts: Vec<Part>,
    bytes: usize,
    pending: Option<Receipt>,
    edition: u64,
}

/// A successful unrelated library operation must not dismiss an unsaved editor.
#[derive(Clone)]
struct Receipt {
    before: u64,
    profile: u64,
    digest: String,
}

impl Receipt {
    fn matches(&self, status: &Status, revision: u64) -> bool {
        if revision == self.before
            || status.save_failed
            || status.library.busy
            || !matches!(status.library.result, Some(Ok(_)))
        {
            return false;
        }
        let Some(path) = status
            .library
            .cards
            .iter()
            .find(|c| c.id == self.profile && !c.remote)
            .and_then(|c| c.local.as_deref())
        else {
            return false;
        };
        source(path, &session::data_dir()).is_ok_and(|file| {
            read_snapshot(&file).is_ok_and(|text| file_hash(&text) == self.digest)
        })
    }
}

impl Draft {
    fn read(profile: u64, path: &Path) -> Result<Self> {
        let (original, body, crlf) = document::open(path).map_err(|_| "storage")?;
        Self::split(profile, path.into(), original, crlf, body, None)
    }

    fn preview(profile: u64, revision: u64, body: String) -> Result<Self> {
        Self::split(
            profile,
            PathBuf::new(),
            String::new(),
            false,
            body,
            Some(revision),
        )
    }

    fn split(
        profile: u64,
        source: PathBuf,
        original: String,
        crlf: bool,
        body: String,
        preview: Option<u64>,
    ) -> Result<Self> {
        if body.len() > document::MAX_BYTES {
            return Err("too_large");
        }
        let mut parts = Vec::new();
        let mut start = 0;
        loop {
            let mut end = body.floor_char_boundary((start + CHUNK).min(body.len()));
            // Prefer complete lines. A single large inline list must still fit.
            if end < body.len()
                && let Some(n) = body[start..end].rfind('\n')
                && n >= CHUNK / 2
            {
                end = start + n + 1;
            }
            parts.push(Part {
                start,
                end,
                replacement: None,
            });
            if end == body.len() {
                break;
            }
            start = end;
        }
        Ok(Self {
            profile,
            original,
            crlf,
            source,
            preview,
            parts,
            bytes: body.len(),
            pending: None,
            edition: 0,
            body: body.into(),
        })
    }

    fn text<'a>(&'a self, part: &'a Part) -> &'a str {
        part.replacement
            .as_deref()
            .unwrap_or(&self.body[part.start..part.end])
    }

    fn page(&self, token: u64, index: usize) -> Result<Value> {
        let part = self.parts.get(index).ok_or("invalid")?;
        let dirty = self.parts.iter().any(|p| p.replacement.is_some());
        Ok(
            json!({"token":token,"index":index,"pages":self.parts.len(),"dirty":dirty,
            "changed":part.replacement.is_some(),"text":self.text(part),"limit":EDIT,
            "original_size":part.end - part.start}),
        )
    }

    fn change(&mut self, index: usize, text: String) -> Result<()> {
        let part = self.parts.get(index).ok_or("invalid")?;
        let text = text.replace("\r\n", "\n");
        let size = self.bytes - self.text(part).len() + text.len();
        if text.len() > EDIT || size > document::MAX_BYTES {
            return Err("document_limit");
        }
        let part = &mut self.parts[index];
        part.replacement = (text != self.body[part.start..part.end]).then(|| text.into());
        self.pending = None;
        self.edition = self.edition.wrapping_add(1);
        self.bytes = size;
        Ok(())
    }

    fn assemble(&self) -> String {
        let mut out = String::with_capacity(self.bytes);
        for p in &self.parts {
            out.push_str(self.text(p));
        }
        out
    }

    fn find(&self, token: u64, index: usize, after: usize, query: &str) -> Result<Value> {
        let current = self.parts.get(index).ok_or("invalid")?;
        if query.is_empty()
            || query.len() > 512
            || after > self.text(current).encode_utf16().count()
        {
            return Err("invalid");
        }
        let mut at = self.parts[..index]
            .iter()
            .map(|p| self.text(p).len())
            .sum::<usize>();
        let mut units = 0;
        for ch in self.text(current).chars() {
            if units >= after {
                break;
            }
            at += ch.len_utf8();
            units += ch.len_utf16();
        }
        // Look across chunk boundaries. TextFieldValue measures offsets in UTF-16.
        let body = self.assemble();
        let Some(hit) = body[at..]
            .find(query)
            .map(|n| n + at)
            .or_else(|| body.find(query))
        else {
            return Ok(json!({"found":false}));
        };
        let mut start = 0;
        for (i, p) in self.parts.iter().enumerate() {
            let end = start + self.text(p).len();
            if hit < end {
                let mut page = self.page(token, i)?;
                page["found"] = true.into();
                page["start"] = body[start..hit].encode_utf16().count().into();
                page["end"] = body[start..(hit + query.len()).min(end)]
                    .encode_utf16()
                    .count()
                    .into();
                return Ok(page);
            }
            start = end;
        }
        Err("invalid")
    }

    fn prepare(&self, path: &Path, name: Option<String>) -> Result<Option<Operation>> {
        let text = document::restore_newlines(self.assemble(), self.crlf);
        if text.len() > document::MAX_BYTES {
            return Err("document_limit");
        }
        let id = self.profile;
        if let Some(name) = name {
            let name = crate::profiles::copy_name(&name)?;
            return Ok(Some(Operation::SaveDraftAs { id, text, name }));
        }
        if path != self.source || !read_snapshot(path).is_ok_and(|s| file_hash(&s) == self.original)
        {
            return Ok(None);
        }
        // The catalog compares the original again immediately before committing.
        Ok(Some(Operation::SaveLocal {
            id,
            original: self.original.clone(),
            text,
        }))
    }
}

#[derive(Default)]
struct Store {
    token: u64,
    active: Option<Draft>,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    token: 0,
    active: None,
});

impl Store {
    fn check(&mut self, token: u64, id: u64) -> Result<&mut Draft> {
        if token != self.token {
            return Err("stale");
        }
        self.active
            .as_mut()
            .filter(|d| d.profile == id)
            .ok_or("stale")
    }
    fn open(&mut self, doc: Draft) -> Result<Value> {
        self.token = self.token.wrapping_add(1).max(1);
        let mut page = doc.page(self.token, 0)?;
        // Allow an Activity to replay only edits made against exactly the same source after rebinding.
        if doc.preview.is_none() {
            page["base"] = json!(doc.original);
        }
        self.active = Some(doc);
        Ok(page)
    }
}

/// Hand an unsaved draft directly to the shared checker, never through the UI.
pub(super) fn check_edition(id: u64, token: u64) -> Result<u64> {
    let mut store = STORE.lock().map_err(|_| "storage")?;
    let doc = store.check(token, id)?;
    if doc.preview.is_some() || doc.pending.is_some() {
        return Err("check_stale");
    }
    Ok(doc.edition)
}

pub(super) fn check_body(id: u64, token: u64, edition: u64) -> Result<String> {
    let mut store = STORE.lock().map_err(|_| "storage")?;
    let doc = store.check(token, id)?;
    if doc.preview.is_some() || doc.pending.is_some() || doc.edition != edition {
        return Err("check_stale");
    }
    let text = document::restore_newlines(doc.assemble(), doc.crlf);
    if text.len() > document::MAX_BYTES {
        return Err("document_limit");
    }
    Ok(text)
}

pub(crate) fn release() {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).active = None;
}

fn source(path: &Path, root: &Path) -> Result<PathBuf> {
    let root = root.canonicalize().map_err(|_| "storage")?;
    let file = path.canonicalize().map_err(|_| "storage")?;
    let managed = ["profiles", "merged", "pasted", "restored"]
        .iter()
        .any(|folder| file.parent() == Some(root.join(folder).as_path()));
    if path.is_symlink() || !file.is_file() || !managed {
        return Err("profile");
    }
    Ok(file)
}

fn visible() -> Result<()> {
    if session::VISIBLE.load(Ordering::Acquire) {
        Ok(())
    } else {
        Err("stale")
    }
}

pub(super) fn handle(status: &Status, revision: u64, key: &str, command: Command) -> Result<Value> {
    let id = key.parse::<u64>().map_err(|_| "profile")?;
    if let Command::Close { token } = command {
        // Disposal can run after a page change, disconnect or replacement.
        let mut store = STORE.lock().map_err(|_| "storage")?;
        if store.check(token, id).is_ok() {
            store.active = None;
        }
        return Ok(json!({}));
    }
    visible()?;
    let card = card(status, key)?;
    let path = || {
        card.local
            .as_deref()
            .filter(|_| !card.remote)
            .ok_or("profile")
    };
    if matches!(
        command,
        Command::Open {} | Command::History { .. } | Command::Effective {}
    ) {
        if status.library.busy {
            return Err("busy");
        }
        let doc = match command {
            Command::Open {} => Draft::read(id, &source(path()?, &session::data_dir())?)?,
            Command::History { version } => {
                crate::profiles::check_version(&crate::profiles::history(id)?, &version)?;
                let text = crate::profiles::query_with_timeout(
                    |tx| Message::ReadVersion { id, version, tx },
                    12,
                )?
                .map_err(|_| "profile")?;
                let body =
                    clashlite::core::redacted_profile(&text).map_err(|_| "document_invalid")?;
                Draft::preview(id, revision, body)?
            }
            Command::Effective {} => {
                // Rendering uses the selected file and saved settings, even with the core stopped.
                if !card.active {
                    return Err("profile");
                }
                let body = crate::profiles::query_with_timeout(Message::RenderConfig, 12)?
                    .map_err(|_| "document_invalid")?;
                Draft::preview(id, revision, body)?
            }
            _ => unreachable!(),
        };
        if session::library_results() != revision {
            return Err("stale");
        }
        let mut store = STORE.lock().map_err(|_| "storage")?;
        visible()?;
        return store.open(doc);
    }
    let mut store = STORE.lock().map_err(|_| "storage")?;
    visible()?;
    if let Some(generation) = store.active.as_ref().and_then(|d| d.preview) {
        if generation != revision {
            return Err("stale");
        }
        if !matches!(command, Command::Page { .. } | Command::Find { .. }) {
            return Err("invalid");
        }
    }
    match command {
        Command::Page { token, index } => store.check(token, id)?.page(token, index),
        Command::Edit { token, index, text } => {
            let doc = store.check(token, id)?;
            doc.change(index, text)?;
            doc.page(token, index)
        }
        Command::Find {
            token,
            index,
            query,
            after,
        } => {
            let doc = store.check(token, id)?.clone();
            drop(store);
            doc.find(token, index, after, &query)
        }
        Command::Compare { token, offset } => {
            let doc = store.check(token, id)?.clone();
            drop(store);
            let file = source(path()?, &session::data_dir())?;
            let lines =
                document::compare_lines(&file, &doc.assemble()).map_err(|_| "document_compare")?;
            visible()?;
            Ok(projected_page(lines.iter(), offset, |line| {
                json!(line.chars().take(512).collect::<String>())
            }))
        }
        Command::Verify { token } => {
            let receipt = store.check(token, id)?.pending.clone().ok_or("stale")?;
            drop(store);
            let committed = receipt.matches(status, revision);
            visible()?;
            Ok(json!({"committed":committed && session::library_results()==revision}))
        }
        Command::Save { token, name } => {
            if status.library.busy {
                return Err("busy");
            }
            let doc = store.check(token, id)?.clone();
            drop(store);
            let path = if name.is_none() {
                let Ok(valid) = source(path()?, &session::data_dir()) else {
                    return Ok(json!({"conflict":true}));
                };
                valid
            } else {
                doc.source.clone()
            };
            let Some(op) = doc.prepare(&path, name)? else {
                return Ok(json!({"conflict":true}));
            };
            let (profile, text) = match &op {
                Operation::SaveLocal { id, text, .. } => (*id, text),
                Operation::SaveDraftAs { text, .. } => (
                    status
                        .library
                        .cards
                        .iter()
                        .map(|c| c.id)
                        .max()
                        .unwrap_or(0)
                        .checked_add(1)
                        .ok_or("invalid")?,
                    text,
                ),
                _ => unreachable!(),
            };
            let receipt = Receipt {
                before: revision,
                profile,
                digest: file_hash(text),
            };
            let mut store = STORE.lock().map_err(|_| "storage")?;
            visible()?;
            if session::library_results() != revision {
                return Err("stale");
            }
            store.check(token, id)?.pending = Some(receipt);
            let mut response = send(Message::Subscription(op));
            response["before"] = revision.into();
            Ok(response)
        }
        Command::Close { .. }
        | Command::Open { .. }
        | Command::History { .. }
        | Command::Effective {} => unreachable!(),
    }
}

#[cfg(test)]
mod tests;
