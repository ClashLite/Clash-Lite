use super::*;

fn with_draft(text: &str, test: impl FnOnce(Draft, &Path)) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("active.yaml");
    std::fs::write(&path, text).unwrap();
    let draft = Draft::read(7, &path).unwrap();
    test(draft, &path);
}

#[test]
fn chunks_preserve_multi_byte_characters_boundaries_and_line_endings() {
    for original in [
        "".to_owned(),
        "x".repeat(CHUNK),
        "😺中文\n".repeat(2400),
        "😀".repeat(3101),
        "配置信息\r\n".repeat(2200),
    ] {
        with_draft(&original, |doc, _| {
            let mut raw = String::new();
            for index in 0..doc.parts.len() {
                let page = doc.page(9, index).unwrap();
                let text = page["text"].as_str().unwrap();
                assert!(text.len() <= CHUNK);
                assert_eq!(page["dirty"], false);
                raw.push_str(text);
            }
            assert_eq!(document::restore_newlines(raw, doc.crlf), original);
            assert!(doc.page(9, doc.parts.len()).is_err());
        });
    }
}

#[test]
fn labels_and_search_use_utf16_and_wrap_across_page_splits() {
    let raw = format!("🙂abc中abc{}XY", "a".repeat(CHUNK - 14));
    with_draft(&raw, |mut doc, _| {
        assert_eq!(doc.parts.len(), 2);
        let first = doc.find(2, 0, 0, "abc").unwrap();
        assert_eq!(
            (first["start"].as_u64(), first["end"].as_u64()),
            (Some(2), Some(5))
        );
        assert_eq!(doc.find(2, 0, 5, "abc").unwrap()["start"], 6);
        assert_eq!(doc.find(2, 1, 0, "abc").unwrap()["start"], 2);
        assert_eq!(doc.find(2, 0, 0, "XY").unwrap()["index"], 0);
        assert_eq!(doc.find(2, 0, 0, "Y").unwrap()["index"], 1);
        assert_eq!(doc.find(2, 0, 0, "absent").unwrap(), json!({"found":false}));
        assert!(doc.find(2, 2, 0, "Y").is_err());
        assert!(doc.find(2, 0, usize::MAX, "Y").is_err());
        assert!(doc.find(2, 0, 0, "").is_err());
        doc.change(0, "".into()).unwrap();
        assert_eq!(doc.find(2, 0, 0, "Y").unwrap()["index"], 1);
    });
}

#[test]
fn edited_pages_can_be_reverted_and_draft_survives_conflicts() {
    with_draft("mode: rule\r\n", |mut doc, path| {
        doc.change(0, "mode: global\n".into()).unwrap();
        assert_eq!(doc.page(6, 0).unwrap()["dirty"], true);
        let op = doc.prepare(path, None).unwrap().unwrap();
        assert!(
            matches!(op,Operation::SaveLocal{id:7,original,text} if original==file_hash("mode: rule\r\n") && text=="mode: global\r\n")
        );
        assert!(
            doc.prepare(&path.with_extension("new"), None)
                .unwrap()
                .is_none()
        );
        std::fs::write(path, "mode: direct\n").unwrap();
        assert!(doc.prepare(path, None).unwrap().is_none());
        assert!(matches!(doc.prepare(path,Some("another".into())).unwrap(),
                Some(Operation::SaveDraftAs{id:7,name,text}) if name=="another"&&text=="mode: global\r\n"));
        assert!(doc.prepare(path, Some("  ".into())).is_err());
        doc.change(0, "mode: rule\r\n".into()).unwrap();
        assert_eq!(doc.page(6, 0).unwrap()["dirty"], false);
    });
}

#[test]
fn byte_limits_reject_growth_before_mutation_and_after_crlf_expansion() {
    with_draft(&"x".repeat(document::MAX_BYTES), |mut doc, _| {
        assert_eq!(doc.change(0, "x".repeat(CHUNK + 1)), Err("document_limit"));
        assert_eq!(doc.bytes, document::MAX_BYTES);
        assert!(doc.parts[0].replacement.is_none());
        assert_eq!(doc.change(usize::MAX, "".into()), Err("invalid"));
    });
    with_draft(
        &format!("{}\r\n", "x".repeat(document::MAX_BYTES - 2)),
        |mut doc, path| {
            doc.change(0, "\n".repeat(CHUNK)).unwrap();
            assert!(matches!(doc.prepare(path, None), Err("document_limit")));
        },
    );
    with_draft("x", |mut doc, _| {
        assert_eq!(doc.change(0, "a".repeat(EDIT + 1)), Err("document_limit"));
        doc.change(0, "\0".repeat(EDIT)).unwrap();
        assert!(doc.page(4, 0).unwrap().to_string().len() < super::super::LIMIT);
    });
}

#[test]
fn reopening_invalidates_old_tokens_and_another_profile_cannot_read_a_page() {
    with_draft("private", |draft, path| {
        let mut store = Store::default();
        let one = store.open(draft.clone()).unwrap();
        assert!(store.check(store.token, 8).is_err());
        let two = store.open(draft).unwrap();
        assert_ne!(one["token"], two["token"]);
        assert!(store.check(one["token"].as_u64().unwrap(), 7).is_err());
        assert!(store.check(two["token"].as_u64().unwrap(), 7).is_ok());
        assert!(source(path, path.parent().unwrap()).is_err());
        let folder = path.parent().unwrap().join("profiles");
        std::fs::create_dir_all(&folder).unwrap();
        let managed = folder.join("private.yaml");
        std::fs::write(&managed, "mode: direct").unwrap();
        assert!(source(&managed, path.parent().unwrap()).is_ok());
        let other = tempfile::tempdir().unwrap();
        assert!(source(path, other.path()).is_err());
        assert!(source(path.parent().unwrap(), path.parent().unwrap()).is_err());
    });
}
