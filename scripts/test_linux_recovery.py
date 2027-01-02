"""Run a debug build in a private GNOME keyfile session, without touching dconf."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time


def wait_for(predicate, label):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.12)
    raise RuntimeError(f"Timed out waiting for {label}")


def listening(port):
    with socket.socket() as sock:
        sock.settimeout(0.3)
        return sock.connect_ex(("127.0.0.1", port)) == 0


def stop_test_guard(host, binary):
    # Freeze only our child while finding its private helper. A pidfd keeps
    # the signal bound to the original process even if the PID is recycled.
    host.send_signal(signal.SIGSTOP)
    for tasks in Path(f"/proc/{host.pid}/task").glob("*/children"):
        for pid in tasks.read_text().split():
            path = Path("/proc") / pid
            try:
                with os.fdopen(os.pidfd_open(int(pid)), "rb", buffering=0) as handle:
                    args = (path / "cmdline").read_bytes().split(b"\0")
                    if (args[1:3] == [b"--proxy-guard", b"--dev-host"]
                            and (path / "exe").resolve() == binary
                            and (path / "cwd").resolve() == Path(f"/proc/{host.pid}/cwd").resolve()):
                        signal.pidfd_send_signal(handle.fileno(), signal.SIGKILL)
                        return
            except FileNotFoundError:
                continue
    raise AssertionError("No private guard for the test host")


def exercise(binary, root, protect=False, external=False, tree=False, reused=False):
    env = dict(os.environ, HOME=str(root), XDG_DATA_HOME=str(root),
               XDG_CONFIG_HOME=str(root), XDG_CACHE_HOME=str(root / "cache"),
               XDG_CURRENT_DESKTOP="GNOME", GSETTINGS_BACKEND="keyfile")
    data = root / "app.clashlite.nsh.dev/core"
    data.mkdir(parents=True)
    backup = data / "proxy-restore.json"
    profile = data / "synthetic.yaml"
    profile.write_text("mode: rule\nrules: ['MATCH,DIRECT']\n", encoding="utf8")

    def settings(op, schema, key, *values):
        return subprocess.check_output(
            ["gsettings", op, "org.gnome.system.proxy" + schema, key, *values],
            text=True, env=env, timeout=5).strip()

    def launch():
        return subprocess.Popen([str(binary), "--tray", "--dev-host", "--watch-pipe"],
                                env=env, cwd=root, stdin=subprocess.PIPE)

    def stop(proc):
        proc.stdin.close()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            raise

    settings("set", ".http", "host", "'old.test'")
    settings("set", "", "mode", "'none'")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    prefs = dict(fail_closed=protect, startup_proxy=True, auto_update_check=False,
                 startup_tun=False, startup_running=True, mixed_port=port, fallback=False)
    config = data / "files.json"
    config.write_text(json.dumps(dict(prefs=prefs, yaml=str(profile))), encoding="utf8")
    proc = launch()
    try:
        wait_for(lambda: backup.exists() and listening(port)
                 and settings("get", "", "mode") == "'manual'", "local takeover")
        for protocol in (".http", ".https"):
            assert settings("get", protocol, "host") == "'127.0.0.1'"
            assert int(settings("get", protocol, "port")) == port
        if external:
            settings("set", "", "mode", "'auto'")
        if tree:
            try:
                stop_test_guard(proc, binary)
            finally:
                proc.kill()
        else:
            proc.kill()
    finally:
        stop(proc)
    wait_for(lambda: not listening(port), "core termination")
    if tree:
        time.sleep(1)
        assert settings("get", "", "mode") == "'manual'" and backup.exists()
        prefs.update(startup_proxy=False, startup_running=False)
        config.write_text(json.dumps(dict(prefs=prefs, yaml=str(profile))), encoding="utf8")
        with socket.socket() as owner:
            if reused:
                owner.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                owner.bind(("127.0.0.1", port))
                owner.listen()
            proc = launch()
            try:
                if reused:
                    # A replacement listener now owns the port named by the old
                    # system proxy. Keep the backup and report the conflict
                    # instead of forgetting how to restore the original state.
                    time.sleep(3)
                    assert backup.exists()
                    assert settings("get", "", "mode") == "'manual'"
                    assert int(settings("get", ".http", "port")) == port
                    print("preserved replacement listener and retained recovery backup")
                    return
                wait_for(lambda: not backup.exists(), "restart cleanup")
            finally:
                stop(proc)
    else:
        wait_for(lambda: not backup.exists(), "guard cleanup")
    assert settings("get", "", "mode") == ("'auto'" if external else "'none'")
    if not external:
        assert settings("get", ".http", "host") == "'old.test'"
    print(f"recovered protected={protect}, external PAC={external}, tree={tree}")


if __name__ == "__main__":
    if not sys.platform.startswith("linux") or not __debug__:
        raise SystemExit("Run on Linux with assertions enabled")
    for flags in [{}, {"external": True}, {"protect": True}, {"tree": True}, {"tree": True, "reused": True}]:
        with tempfile.TemporaryDirectory() as folder:
            exercise(Path(sys.argv[1]).resolve(strict=True), Path(folder), **flags)
