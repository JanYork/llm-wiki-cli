"""Real bundled-daemon acceptance. Run with Python 3 and a built LWC binary.

python3 tests/codegraph_watcher_recovery.py --lwc target/debug/lwc
Optionally pass --runtime /path/to/v1.5.0-lwc.1/darwin-arm64 for offline use.
"""

import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
import time


def wait_for(label, predicate, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {label}")


def run(lwc, runtime, root):
    project = root / "project"
    home = root / "home"
    project.mkdir()
    home.mkdir()
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("LWC_", "CODEGRAPH_", "GIT_", "NODE_"))}
    env.update(HOME=str(home), USERPROFILE=str(home), LWC_PROJECT_ROOT=str(project),
               CODEGRAPH_MCP_LOG_ATTACH="1", CODEGRAPH_DAEMON_IDLE_TIMEOUT_MS="2000",
               CODEGRAPH_WATCH_DEBOUNCE_MS="100")

    def cli(*args):
        return subprocess.run([lwc, *args], cwd=project, env=env, check=True,
                              capture_output=True, timeout=240, stdin=subprocess.DEVNULL).stdout

    cli("init")
    if runtime:
        # Copy only the distribution and manifest; the installed runtime's home
        # contains daemon state and is neither copied nor used by these clients.
        dest = Path(json.loads(cli("cg", "status"))["runtime"])
        dest.mkdir(parents=True)
        shutil.copyfile(runtime / "runtime.json", dest / "runtime.json")
        bundle = "codegraph-" + dest.name
        shutil.copytree(runtime / bundle, dest / bundle)

    file = project / "fixture.ts"

    def edit(name):
        file.write_text(f"export function {name}() {{ return 1; }}\n", encoding="utf-8")
        return hashlib.sha256(file.read_bytes()).hexdigest()

    initial = edit("initialSymbol")
    cli("cg", "init")
    index = project / ".lwc/codegraph"
    db = (index / "codegraph.db").as_uri() + "?mode=ro"
    log = index / "daemon.log"
    pidfile = index / "daemon.pid"
    writer = index / "codegraph.lock"

    def indexed(name, digest):
        # Check actual indexed symbols and file bytes in one read-only snapshot.
        with closing(sqlite3.connect(db, uri=True, timeout=1)) as connection:
            return connection.execute("""
                SELECT count(*) FROM files JOIN nodes ON nodes.file_path = files.path
                WHERE files.path = 'fixture.ts' AND files.content_hash = ? AND nodes.name = ?
            """, (digest, name)).fetchone()[0] == 1

    def read_log(path):
        return path.read_text(errors="replace") if path.exists() else ""

    assert indexed("initialSymbol", initial)
    clients = []
    logs = [root / f"client-{i}.log" for i in range(2)]
    try:
        for path in logs:
            with path.open("wb") as stderr:
                client = subprocess.Popen([lwc, "cg", "serve", "--mcp"], cwd=project, env=env,
                                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=stderr)
            clients.append(client)
            client.stdin.write(json.dumps({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                           "clientInfo": {"name": "watcher-e2e", "version": "1"}}
            }).encode() + b"\n")
            client.stdin.flush()

        wait_for("shared daemon watcher", lambda: "File watcher active" in read_log(log))
        daemon = json.loads(pidfile.read_text())
        identity = f"pid {daemon['pid']}, v{daemon['version']}"
        assert daemon["version"].endswith("+lwc.watch.2")
        wait_for("both clients attached to the same daemon",
                 lambda: all(identity in read_log(path) for path in logs))
        warm = edit("warmWatcher")
        wait_for("warm watcher write", lambda: indexed("warmWatcher", warm))
        wait_for("warm sync completion", lambda: "Auto-synced" in read_log(log))

        # Publish the fixture writer's actual PID atomically.
        owner = root / "writer"
        owner.write_text(str(os.getpid()))
        os.link(owner, writer)
        edit("lockPending")
        wait_for("contention past native retry budget",
                 lambda: "watcher retrying automatically" in read_log(log))
        # An older, still-live lock must survive the native two-minute cutoff.
        old = time.time() - 180
        os.utime(owner, (old, old))
        # More edits during backoff must coalesce without resetting the timer.
        for i in range(10):
            pending_name = f"pendingRevision{i}"
            pending = edit(pending_name)
            time.sleep(0.15)
        wait_for("30s retry cap", lambda: "retry interval capped at 30000ms" in read_log(log), 75)
        assert writer.samefile(owner) and indexed("warmWatcher", warm)
        released = time.monotonic()
        writer.unlink()
        wait_for("pending changes committed after unlock", lambda: indexed(pending_name, pending), 40)
        latency = time.monotonic() - released
        assert 25 <= latency <= 40, f"Unexpected capped retry latency {latency:.2f}s"

        for name in ("afterRecoveryOne", "afterRecoveryTwo"):
            previous = file.stat()
            digest = edit(name)
            if name == "afterRecoveryTwo":
                # Both names have the same length. Pin the old timestamp so
                # even nanosecond-resolution filesystems reproduce the miss.
                os.utime(file, ns=(previous.st_atime_ns, previous.st_mtime_ns))
            wait_for(name, lambda: indexed(name, digest))
            print(f"{name} indexed sha256={digest}", flush=True)
        evidence = read_log(log)
        for event in ("File watcher active", "watcher retrying automatically",
                      "retry interval capped at 30000ms", "Watcher recovered after writer lock"):
            assert evidence.count(event) == 1, event
        assert "File watcher degraded" not in evidence
        assert json.loads(pidfile.read_text()) == daemon
        assert all(client.poll() is None for client in clients)
        print(f"Shared {identity}, unlock to indexed {latency:.2f}s")
    except BaseException:
        for path in [log, *logs]:
            print(f"{path.name}\n{read_log(path)[-3000:]}", flush=True)
        raise
    finally:
        for client in clients:
            client.stdin.close()
        for client in clients:
            try:
                client.wait(timeout=10)
            except subprocess.TimeoutExpired:
                client.kill()
                client.wait()
        wait_for("isolated daemon shutdown", lambda: not pidfile.exists())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lwc", type=Path, required=True)
    parser.add_argument("--runtime", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="lwc-watch-") as folder:
        run(args.lwc.resolve(strict=True), args.runtime, Path(folder).resolve())
