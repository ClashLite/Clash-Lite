//! macOS native compilation. In dev (`debug`) builds each artifact is
//! reused only when its stamp matches the current sources, headers, clang
//! arguments, target, SDK and clang version, and the output on disk is
//! unchanged. Release builds always recompile.

use sha2::{Digest, Sha256};
use std::{env, path::Path, process::Command};

const HEADER: &str = "src/network/macos_proxy_rules.h";
const ENVS: &[&str] = &[
    "SDKROOT",
    "DEVELOPER_DIR",
    "CC",
    "CFLAGS",
    "MACOSX_DEPLOYMENT_TARGET",
];

fn digest(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    (!bytes.is_empty()).then(|| {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    })
}

fn xcrun_text(args: &[&str]) -> String {
    let out = Command::new("xcrun").args(args).output().expect("xcrun");
    assert!(out.status.success(), "xcrun {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct Artifact {
    name: &'static str,
    src: &'static str,
    args: Vec<String>,
    header: bool,
}

pub fn build(target: &str, out_dir: &Path) {
    let arch = if target.starts_with("aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    for f in [
        "src/network/macos.m",
        "src/network/macos_proxy_helper.m",
        HEADER,
        "src/ui/macos.m",
    ] {
        println!("cargo:rerun-if-changed={f}");
    }
    for e in ENVS {
        println!("cargo:rerun-if-env-changed={e}");
    }
    let dev = env::var("PROFILE").as_deref() == Ok("debug");
    let base = if dev {
        format!(
            "{target}\n{arch}\n{}\n{}\n{}\n{}",
            xcrun_text(&["--show-sdk-path"]),
            xcrun_text(&["--sdk", "macosx", "--show-sdk-version"]),
            xcrun_text(&["clang", "--version"]),
            ENVS.iter()
                .map(|e| format!(
                    "{e}={}",
                    env::var_os(e).unwrap_or_default().to_string_lossy()
                ))
                .collect::<Vec<_>>()
                .join("\n")
        )
    } else {
        String::new()
    };
    let clang = |extra: &[&str]| {
        let mut v = vec![
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-mmacosx-version-min=13.0",
        ];
        v.extend(extra);
        v.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    };
    let arts = [
        Artifact {
            name: "macos-proxy.o",
            src: "src/network/macos.m",
            args: clang(&["-Wall", "-Wextra", "-c", "src/network/macos.m"]),
            header: true,
        },
        Artifact {
            name: "macos-proxy-helper",
            src: "src/network/macos_proxy_helper.m",
            args: clang(&[
                "-O2",
                "-Wall",
                "-Wextra",
                "src/network/macos_proxy_helper.m",
                "-framework",
                "Foundation",
                "-framework",
                "Security",
                "-framework",
                "SystemConfiguration",
            ]),
            header: true,
        },
        Artifact {
            name: "macos-ui.o",
            src: "src/ui/macos.m",
            args: clang(&["-Wall", "-Wextra", "-c", "src/ui/macos.m"]),
            header: false,
        },
    ];
    let mut archive_inputs = Vec::new();
    let mut archive_dirty = false;
    for art in arts {
        let out = out_dir.join(art.name);
        let stamp = out_dir.join(format!("{}.stamp", art.name));
        let fingerprint = || {
            let mut inputs = Sha256::new();
            inputs.update(base.as_bytes());
            inputs.update(format!("{:?}", art.args).as_bytes());
            inputs.update(Sha256::digest(std::fs::read(art.src).expect(art.src)));
            if art.header {
                inputs.update(Sha256::digest(std::fs::read(HEADER).expect(HEADER)));
            }
            inputs
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let key = dev.then(fingerprint);
        let cached = key.as_ref().and_then(|key| {
            let previous = std::fs::read_to_string(&stamp).ok()?;
            let sha = digest(&out)?;
            (previous == format!("{key} {sha}")).then_some(sha)
        });
        let sha = cached.unwrap_or_else(|| {
            if art.name != "macos-proxy-helper" {
                archive_dirty = true;
            }
            let status = Command::new("xcrun")
                .args(&art.args)
                .arg("-o")
                .arg(&out)
                .status()
                .expect("macOS clang");
            assert!(status.success(), "clang {}", art.src);
            let sha = digest(&out).expect("missing or empty native output");
            if let Some(key) = key {
                std::fs::write(stamp, format!("{key} {sha}")).expect("save native fingerprint");
            }
            sha
        });
        if art.name == "macos-proxy-helper" {
            println!("cargo:rustc-env=MACOS_PROXY_HELPER_SHA256={sha}");
            println!("cargo:rustc-env=MACOS_PROXY_HELPER_BIN={}", out.display());
        } else {
            archive_inputs.push(out);
        }
    }
    // Archive the ObjC object files into a static library attached to `libclashlite`
    // rather than passing raw `rustc-link-arg` flags to every target (which would
    // leak ObjC objects into standalone examples like `examples/dev.rs` that do not
    // link AppKit/Foundation). `+whole-archive` preserves ObjC `+load` categories.
    let archive = out_dir.join("libclashlite_macos.a");
    if archive_dirty || !archive.exists() {
        let _ = std::fs::remove_file(&archive);
        let status = Command::new("xcrun")
            .args(["ar", "rcs"])
            .arg(&archive)
            .args(&archive_inputs)
            .status()
            .expect("macOS ar");
        assert!(status.success(), "ar libclashlite_macos.a");
    }
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static:+whole-archive=clashlite_macos");
    for framework in [
        "AppKit",
        "CoreGraphics",
        "Foundation",
        "Security",
        "SystemConfiguration",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
