//! Local GPUI development loop. Run with cargo dev from the checkout.
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, SystemTime},
};

type Snapshot = BTreeMap<PathBuf, (SystemTime, u64)>;

fn collect(path: &Path, files: &mut Snapshot) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            collect(&entry?.path(), files)?
        }
    } else if meta.is_file() {
        files.insert(path.to_owned(), (meta.modified()?, meta.len()));
    }
    Ok(())
}
fn snapshot() -> io::Result<Snapshot> {
    let mut files = Snapshot::new();
    for path in ["src", "assets", "Cargo.toml", "Cargo.lock", "build.rs"] {
        collect(Path::new(path), &mut files)?;
    }
    Ok(files)
}
fn panel_only(before: &Snapshot, after: &Snapshot) -> bool {
    before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .all(|path| path == Path::new("src/panel.rs") || path.starts_with("src/panel"))
}
fn stop(child: &mut Child) -> io::Result<()> {
    drop(child.stdin.take());
    child.wait()?;
    Ok(())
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
    if !Command::new(python)
        .args(["scripts/package.py", "--prepare"])
        .arg(&dir)
        .status()?
        .success()
    {
        return Err(io::Error::other("无法准备内置 Concord"));
    }
    let exe = |name: &str| format!("{name}{}", env::consts::EXE_SUFFIX);
    let built = debug.join(exe("clashlite"));
    let host = dir.join(exe("host"));
    let mut child: Option<Child> = None;
    let mut attempted = Snapshot::new();
    let mut active = Snapshot::new();
    let mut slot = "panel-a";
    let mut local_once = env::args_os().any(|arg| arg == "--local-once");
    eprintln!("Clash Lite 开发模式 · 保存源码后自动编译 · Ctrl+C 退出");
    loop {
        if let Some(app) = &mut child
            && app.try_wait()?.is_some()
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
        let Ok(files) = snapshot() else { continue };
        if files == attempted {
            continue;
        }
        thread::sleep(Duration::from_millis(160));
        if snapshot().ok().as_ref() != Some(&files) {
            continue;
        }
        attempted = files;
        let ok = Command::new(env!("CARGO"))
            .args(["build", "--bin", "clashlite"])
            .status()?
            .success();
        if !ok {
            eprintln!("编译失败，保存修改后会自动重试。");
            continue;
        }
        if let Some(app) = &mut child
            && app.try_wait()?.is_some()
        {
            return Ok(());
        }
        // Never replace a running executable on Windows. The host and panel slots
        // are copies, leaving Cargo's output unlocked for the next incremental link.
        if let Some(app) = &mut child
            && panel_only(&active, &attempted)
        {
            fs::copy(&built, dir.join(exe(slot)))?;
            writeln!(app.stdin.as_mut().unwrap(), "{slot}")?;
            slot = if slot == "panel-a" {
                "panel-b"
            } else {
                "panel-a"
            };
            eprintln!("已刷新 GPUI 面板。");
        } else {
            if let Some(app) = &mut child {
                eprintln!("后台代码有变化，正在重启开发实例。");
                stop(app)?
            }
            fs::copy(&built, &host)?;
            let mut command = Command::new(&host);
            command.arg("--dev-host");
            if local_once {
                command.arg("--local-once");
                local_once = false;
            }
            child = Some(command.stdin(Stdio::piped()).spawn()?);
            eprintln!("已启动开发实例，正在监听文件变化。");
        }
        active = attempted.clone();
    }
}
