use super::*;

fn package() -> clashlite::updater::Package {
    serde_json::from_value(json!({"version":"0.7.0","size":8192,"notes":"hidden-notes",
        "installer":true,"tag":"v0.7.0","sha256":"hidden-digest","format":"apk"}))
    .unwrap()
}

#[test]
fn package_details_stay_out_of_status_and_paths_are_not_ipc_inputs() {
    let mut s = Status::default();
    *s.update = State::Downloading {
        package: package(),
        speed: Some(1024),
        received: 4096,
        retries: 1,
        port: Some(15670),
    };
    let status = state(&s);
    assert_eq!(status["speed"], 1024);
    assert_eq!(status["size"], 8192);
    assert_eq!(status["received"], 4096);
    assert!(!status.to_string().contains("hidden"));
    assert!(!status.to_string().contains("15670"));
    for extra in ["path", "url", "digest", "file", "package"] {
        let mut op = json!({"action":"install","version":"0.7.0","confirmed":true});
        op[extra] = "override".into();
        assert!(serde_json::from_value::<Command>(op).is_err());
    }
    assert!(request(&s, Command::Cancel {}).is_ok());
    assert!(request(&s, Command::Check {}).is_err());
    assert!(
        request(
            &s,
            Command::Mirror {
                id: "direct".into()
            }
        )
        .is_err()
    );
}

#[test]
fn channel_switch_is_not_inferred_from_the_target_version_name() {
    let mut s = Status::default();
    *s.update = State::Available(package());
    s.prefs.update_channel = UpdateChannel::Stable;
    assert_eq!(
        state(&s)["toStable"],
        clashlite::updater::is_preview_build()
    );
    s.prefs.update_channel = UpdateChannel::Beta;
    assert_eq!(state(&s)["toStable"], false);
}

#[test]
fn download_is_pinned_to_current_offer_and_saved_channels_are_explicit() {
    let mut s = Status::default();
    *s.update = State::Available(package());
    assert!(
        request(
            &s,
            Command::Download {
                version: "0.7.0".into()
            }
        )
        .is_ok()
    );
    assert!(
        request(
            &s,
            Command::Download {
                version: "0.7.1".into()
            }
        )
        .is_err()
    );
    assert!(
        request(
            &s,
            Command::Mirror {
                id: "https://other.invalid".into()
            }
        )
        .is_err()
    );
    for mirror in UpdateMirror::ALL {
        assert!(
            request(
                &s,
                Command::Mirror {
                    id: mirror.id().into()
                }
            )
            .is_ok()
        );
    }
    s.prefs.auto_update_check = false;
    assert!(request(&s, Command::Foreground {}).is_err());
    assert!(request(&s, Command::Check {}).is_ok());
    if !clashlite::IS_RELEASE {
        assert!(handle(&s, Command::Check {}).is_err());
        assert!(
            handle(
                &s,
                Command::Download {
                    version: "0.7.0".into()
                }
            )
            .is_err()
        );
    }
}
