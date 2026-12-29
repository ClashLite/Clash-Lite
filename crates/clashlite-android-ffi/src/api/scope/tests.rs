use super::super::LIMIT;
use super::*;

fn chunk(list: &[String], offset: usize, token: Option<u64>) -> Chunk {
    Chunk {
        enabled: true,
        include: true,
        revision: "ok".into(),
        repairing: false,
        total: list.len(),
        offset,
        token,
        packages: list.iter().skip(offset).take(PAGE_SIZE).cloned().collect(),
    }
}

#[test]
fn preview_reports_capture_scope_without_package_names_or_fingerprints() {
    let names = ["app.qa.alpha".to_owned(), "app.qa.beta".to_owned()];
    for (enabled, include, invalid) in [
        (false, true, false),
        (true, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let packages = if invalid { &names[0..0] } else { &names[..] };
        assert_eq!(
            selection(enabled, include, packages, invalid, None),
            json!({
                "enabled":enabled, "include":include, "invalid":invalid,"count":packages.len()
            })
        );
    }
}

#[test]
fn maximum_scope_round_trips_in_bounded_pages_and_only_commits_once() {
    let list: Vec<_> = (0..MAX_PACKAGES)
        .map(|i| format!("qa.t{i:04}.{}", "a".repeat(246)))
        .collect();
    assert_eq!(list[0].len(), 255);
    assert!(json!(&list).to_string().len() > LIMIT);
    let mut buf = Buffer::default();
    let mut offset = 0;
    let mut token = None;
    let mut commits = 0;
    while offset < list.len() {
        let page = selection(true, true, &list, false, Some(offset));
        assert_eq!(page["revision"], version(true, true, &list, false));
        assert!(page.to_string().len() < LIMIT);
        let up = chunk(&list, offset, token);
        assert_eq!(page["count"], list.len());
        assert_eq!(page["packages"], json!(up.packages));
        offset += up.packages.len();
        match buf.accept(up, "ok", false).unwrap() {
            Step::More(info) => {
                assert!(offset < list.len());
                assert_eq!(info["accepted"], false);
                assert_eq!(info["offset"], offset);
                token = info["token"].as_u64();
            }
            Step::Complete(done) => {
                assert_eq!(done.packages, list);
                commits += 1;
            }
        }
    }
    assert_eq!(commits, 1);
    assert!(buf.staged.is_none());
    assert!(buf.accept(chunk(&list, 1008, token), "ok", false).is_err());
}

#[test]
fn partial_wrong_scope_and_interrupted_edits_do_not_make_it_to_storage() {
    let list: Vec<_> = (0..128).map(|i| format!("qa.t{i:04}")).collect();
    let v = version(true, true, &list, false);
    assert_ne!(v, version(true, false, &list, false));
    assert_ne!(v, version(true, true, &list[1..], false));
    assert_ne!(v, version(true, true, &list, true));
    for changed in 0..8 {
        let mut buf = Buffer::default();
        let Step::More(a) = buf.accept(chunk(&list, 0, None), "ok", false).unwrap() else {
            panic!()
        };
        let mut next = chunk(&list, PAGE_SIZE, a["token"].as_u64());
        match changed {
            0 => next.include = false,
            1 => next.offset += 1,
            2 => next.token = Some(0),
            3 => next.total -= 1,
            4 => next.enabled = false,
            5 => next.repairing = true,
            6 => next.revision = "different".into(),
            _ => buf.staged = None,
        }
        assert!(buf.accept(next, "ok", false).is_err());
    }
    let mut buf = Buffer::default();
    let first = chunk(&list, 0, None);
    assert!(buf.accept(first, "ok", true).is_err());
    let mut repair = chunk(&list[..3], 0, None);
    repair.repairing = true;
    assert!(matches!(
        buf.accept(repair, "ok", true),
        Ok(Step::Complete(_))
    ));
    let mut wrong = chunk(&list[..3], 0, None);
    wrong.packages[1] = wrong.packages[0].clone();
    assert!(buf.accept(wrong, "ok", false).is_err());
    let mut over = chunk(&list, 0, None);
    over.total = MAX_PACKAGES + 1;
    assert!(buf.accept(over, "ok", false).is_err());
}
