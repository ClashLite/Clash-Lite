//! Local development loop. Run with cargo dev from the checkout.
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_stop_signal(_: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Release);
}

#[cfg(unix)]
fn install_signal_handlers() {
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            handle_stop_signal as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

#[cfg(target_os = "macos")]
fn dev_data_dir() -> Option<PathBuf> {
    env::var_os("CLASH_LITE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|d| d.join(clashlite::DEV_DIR)))
}

#[cfg(target_os = "macos")]
fn stop_dev_agent() {
    if let Some(dir) = dev_data_dir() {
        let _ = clashlite::mac_lite::request_agent_quit(&dir);
    }
}

#[cfg(not(target_os = "macos"))]
fn dev_data_dir() -> Option<PathBuf> {
    env::var_os("CLASH_LITE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|d| d.join(clashlite::DEV_DIR)))
}

fn take_dev_relaunch() -> Option<String> {
    let dir = dev_data_dir()?;
    let marker = dir.join("dev-relaunch");
    let backend = fs::read_to_string(&marker).ok()?;
    let _ = fs::remove_file(&marker);
    let trimmed = backend.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(not(target_os = "macos"))]
fn stop_dev_agent() {}

type Snapshot = BTreeMap<PathBuf, (SystemTime, u64)>;
type LockStamp = (SystemTime, u64);

const WATCHED: [&str; 10] = [
    "src",
    "crates",
    "assets",
    "icons",
    "locales",
    "build",
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    LOCK_PATH,
];
const LOCK_PATH: &str = "scripts/concord.lock";

fn collect(root: &Path, path: &Path, files: &mut Snapshot) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            collect(root, &entry?.path(), files)?
        }
    } else if meta.is_file() {
        let rel = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        files.insert(rel, (meta.modified()?, meta.len()));
    }
    Ok(())
}
fn snapshot_at(root: &Path, paths: &[&str]) -> io::Result<Snapshot> {
    let mut files = Snapshot::new();
    for path in paths {
        let full = root.join(path);
        match collect(root, &full, &mut files) {
            // 新建中的目录、原子替换的空窗都按缺失处理，下轮再纳入。
            Err(e)
                if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(&full).is_err() => {}
            result => result?,
        }
    }
    Ok(files)
}
fn snapshot() -> io::Result<Snapshot> {
    snapshot_at(Path::new(""), &WATCHED)
}
fn lock_stamp(files: &Snapshot) -> Option<LockStamp> {
    files.get(Path::new(LOCK_PATH)).cloned()
}
fn prepare_needed(prepared: &Option<LockStamp>, files: &Snapshot) -> bool {
    *prepared != lock_stamp(files)
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Skip,
    Build,
    Prepare,
    Restart,
}
fn step(
    files: &Snapshot,
    applied: &Snapshot,
    failed: &Snapshot,
    built: Option<&Snapshot>,
    prepared: &Option<LockStamp>,
) -> Step {
    if files == applied || files == failed {
        Step::Skip
    } else if built != Some(files) {
        Step::Build
    } else if prepare_needed(prepared, files) {
        Step::Prepare
    } else {
        Step::Restart
    }
}

fn stop(child: &mut Child) -> io::Result<()> {
    drop(child.stdin.take());
    child.wait()?;
    Ok(())
}
fn prepare(python: &str, dir: &Path) -> io::Result<bool> {
    Ok(Command::new(python)
        .args(["scripts/package.py", "--prepare"])
        .arg(dir)
        .status()?
        .success())
}

fn main() -> io::Result<()> {
    env::set_current_dir(env!("CARGO_MANIFEST_DIR"))?;
    let example = env::current_exe()?;
    let debug = example.parent().unwrap().parent().unwrap();
    let dir = debug.join("clashlite-dev");
    fs::create_dir_all(&dir)?;
    let lock = fs::File::create(dir.join("watch.lock"))?;
    if lock.try_lock().is_err() {
        eprintln!("Clash Lite 开发模式已运行。");
        return Ok(());
    }
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut prepared = lock_stamp(&snapshot()?);
    if !prepare(python, &dir)? {
        return Err(io::Error::other("无法准备内置 Concord"));
    }
    let exe = |name: &str| format!("{name}{}", env::consts::EXE_SUFFIX);
    let built_bin = debug.join(exe("clashlite"));
    let host = dir.join(exe("host"));
    let mut child: Option<Child> = None;
    let mut applied = Snapshot::new();
    let mut failed = Snapshot::new();
    let mut built: Option<Snapshot> = None;
    let mut retry_at = Instant::now();
    let tray = env::args_os().any(|arg| arg == "--tray");
    let local_once = env::args_os().any(|arg| arg == "--local-once");
    install_signal_handlers();
    eprintln!("Clash Lite 开发模式 · 保存源码后自动编译 · Ctrl+C 退出");
    loop {
        if STOP_REQUESTED.load(Ordering::Acquire) {
            if let Some(app) = &mut child {
                let _ = stop(app);
            }
            stop_dev_agent();
            return Ok(());
        }
        if let Some(app) = &mut child
            && app.try_wait()?.is_some()
        {
            if let Some(backend) = take_dev_relaunch() {
                eprintln!("界面引擎切换为 {backend}，正在重启开发实例。");
                let mut command = Command::new(&host);
                command.args(["--dev-host", "--watch-pipe", "--reload", "--ui", &backend]);
                if tray {
                    command.arg("--tray");
                }
                if local_once {
                    command.arg("--local-once");
                }
                child = Some(command.stdin(Stdio::piped()).spawn()?);
                continue;
            }
            stop_dev_agent();
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
        let Ok(files) = snapshot() else { continue };
        let mut current = step(&files, &applied, &failed, built.as_ref(), &prepared);
        if current == Step::Skip {
            continue;
        }
        if current == Step::Prepare && Instant::now() < retry_at {
            continue;
        }
        thread::sleep(Duration::from_millis(160));
        if snapshot().ok().as_ref() != Some(&files) {
            continue;
        }
        if current == Step::Build {
            let ok = Command::new(env!("CARGO"))
                .args(["build", "--bin", "clashlite"])
                .status()?
                .success();
            if !ok {
                // 记为失败快照：不再空转编译，下次保存自动重试，旧实例不动。
                eprintln!("编译失败，保存修改后会自动重试。");
                failed = files;
                built = None;
                continue;
            }
            if snapshot().ok().as_ref() != Some(&files) {
                built = None;
                continue;
            }
            built = Some(files.clone());
            current = step(&files, &applied, &failed, built.as_ref(), &prepared);
        }
        if current == Step::Prepare {
            // 锁文件变了：必须在停旧实例前重新 prepare，失败保留旧实例并只重试这步。
            if !matches!(prepare(python, &dir), Ok(true)) {
                eprintln!("内置 Concord 准备失败，旧实例继续运行，稍后自动重试。");
                retry_at = Instant::now() + Duration::from_secs(2);
                continue;
            }
            if snapshot().ok().as_ref() != Some(&files) {
                prepared = None;
                continue;
            }
            prepared = lock_stamp(&files);
            current = Step::Restart;
        }
        debug_assert_eq!(current, Step::Restart);
        if let Some(app) = &mut child
            && app.try_wait()?.is_some()
        {
            if let Some(backend) = take_dev_relaunch() {
                eprintln!("界面引擎切换为 {backend}，正在重启开发实例。");
                let mut command = Command::new(&host);
                command.args(["--dev-host", "--watch-pipe", "--reload", "--ui", &backend]);
                if tray {
                    command.arg("--tray");
                }
                if local_once {
                    command.arg("--local-once");
                }
                child = Some(command.stdin(Stdio::piped()).spawn()?);
                continue;
            }
            stop_dev_agent();
            return Ok(());
        }
        if let Some(app) = &mut child {
            eprintln!("源码有变化，正在重启开发实例。");
            stop(app)?
        }
        fs::copy(&built_bin, &host)?;
        let mut command = Command::new(&host);
        command.args(["--dev-host", "--watch-pipe"]);
        if tray {
            command.arg("--tray");
        }
        if child.is_some() {
            command.arg("--reload");
        }
        if local_once {
            command.arg("--local-once");
        }
        child = Some(command.stdin(Stdio::piped()).spawn()?);
        applied = files;
        failed = Snapshot::new();
        built = None;
        eprintln!("已启动开发实例，正在监听文件变化。");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempTree(tempfile::TempDir);
    impl TempTree {
        fn new(name: &str) -> Self {
            let tree = Self(tempfile::Builder::new().prefix(name).tempdir().unwrap());
            tree.write("src/main.rs", "a");
            tree.write("crates/clashlite-regions/src/lib.rs", "a");
            tree.write("locales/en.json", "a");
            tree.write("build/i18n.rs", "a");
            tree.write(LOCK_PATH, "v1");
            tree
        }
        fn write(&self, rel: &str, content: &str) {
            let path = self.0.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        fn replace(&self, rel: &str, tmp: &str, content: &str) {
            thread::sleep(Duration::from_millis(20));
            self.write(tmp, content);
            fs::rename(self.0.path().join(tmp), self.0.path().join(rel)).unwrap();
        }
        fn snap(&self) -> Snapshot {
            snapshot_at(self.0.path(), &WATCHED).unwrap()
        }
    }
    #[test]
    fn consecutive_saves_are_detected_until_settled() {
        let tree = TempTree::new("saves");
        let first = tree.snap();
        for key in [
            "src/main.rs",
            "crates/clashlite-regions/src/lib.rs",
            "locales/en.json",
            "build/i18n.rs",
            LOCK_PATH,
        ] {
            assert!(first.contains_key(Path::new(key)), "missing {key}");
        }
        thread::sleep(Duration::from_millis(20));
        tree.write("src/main.rs", "ab");
        let second = tree.snap();
        assert_ne!(first, second);
        thread::sleep(Duration::from_millis(20));
        tree.write("src/main.rs", "abc");
        let third = tree.snap();
        // 连续保存未稳定时与上一快照不同，停手后才与当前磁盘一致。
        assert_ne!(second, third);
        assert_eq!(third, tree.snap());
    }

    #[test]
    fn atomic_replacement_is_seen() {
        let tree = TempTree::new("replace");
        let before = tree.snap();
        tree.replace("src/main.rs", "src/.main.rs.tmp", "b");
        let after = tree.snap();
        assert_ne!(before, after);
        assert_eq!(after[Path::new("src/main.rs")].1, 1);

        let prepared = lock_stamp(&before);
        tree.replace(LOCK_PATH, "scripts/.concord.lock.tmp", "v2");
        let lock_after = tree.snap();
        assert!(prepare_needed(&prepared, &lock_after));
        assert_ne!(after, lock_after);
    }

    #[test]
    fn lock_prepare_failure_keeps_old_and_retries_prepare_only() {
        let tree = TempTree::new("prepare-retry");
        let applied = tree.snap();
        let prepared = lock_stamp(&applied);
        tree.replace(LOCK_PATH, "scripts/.concord.lock.tmp", "v2");
        let files = tree.snap();

        assert_eq!(
            step(&files, &applied, &Snapshot::new(), None, &prepared),
            Step::Build
        );
        let built = Some(files.clone());
        assert_eq!(
            step(
                &files,
                &applied,
                &Snapshot::new(),
                built.as_ref(),
                &prepared
            ),
            Step::Prepare
        );
        // prepare 失败时 prepared 与 applied 不变：下一步仍是 Prepare，不重编译、不停旧实例。
        assert_ne!(lock_stamp(&files), prepared);
        assert_eq!(
            step(
                &files,
                &applied,
                &Snapshot::new(),
                built.as_ref(),
                &prepared
            ),
            Step::Prepare
        );
        // 重试成功后才进入 Restart，应用后不再重复处理。
        let prepared = lock_stamp(&files);
        assert_eq!(
            step(
                &files,
                &applied,
                &Snapshot::new(),
                built.as_ref(),
                &prepared
            ),
            Step::Restart
        );
        assert_eq!(
            step(&files, &files, &Snapshot::new(), built.as_ref(), &prepared),
            Step::Skip
        );
    }

    #[test]
    fn build_failure_retries_on_next_save() {
        let tree = TempTree::new("build-retry");
        let applied = tree.snap();
        let prepared = lock_stamp(&applied);
        thread::sleep(Duration::from_millis(20));
        tree.write("src/main.rs", "broken");
        let failed = tree.snap();
        assert_eq!(
            step(&failed, &applied, &Snapshot::new(), None, &prepared),
            Step::Build
        );
        assert_eq!(
            step(&failed, &applied, &failed, None, &prepared),
            Step::Skip
        );
        thread::sleep(Duration::from_millis(20));
        tree.write("src/main.rs", "fixed!");
        let retry = tree.snap();
        assert_eq!(
            step(&retry, &applied, &failed, None, &prepared),
            Step::Build
        );
    }
}
