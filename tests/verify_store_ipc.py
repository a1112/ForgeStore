#!/usr/bin/env python3
"""Run the real ForgeStore service and CLI against an isolated provider without Qt."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time


REPO = Path(__file__).resolve().parents[1]
FIXTURES = REPO / "crates/forge-store-core/tests/fixtures"
APP = "ipc-fixture"


def wait_for(check, description, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.06)
    raise TimeoutError(description)


def seed(root):
    shutil.copytree(FIXTURES / "store-ipc", root / "share/tuf")
    payload = next((FIXTURES / "v1/targets").glob("*.fixture.bin")).read_bytes()
    digest = hashlib.sha256(payload).hexdigest()
    (root / "cache").mkdir()
    (root / "cache" / digest).write_bytes(payload)
    (root / "bin").mkdir()
    provider = root / "bin/compatforge-cli"
    shutil.copyfile(REPO / "tests/fixtures/store_ipc_provider.py", provider)
    provider.chmod(0o700)
    state = root / "provider"
    state.mkdir()
    report = json.loads((REPO / "contracts/compatforge-provider-lock-v1.json").read_bytes())
    report["sourceDirty"] = False
    for file, value in {
        "report.json": report,
        "definition.json": {"id": APP, "version": "1", "installer": {
            "fileName": "fixture-install.exe", "sha256": digest}},
        "jobs.json": [],
    }.items():
        (state / file).write_text(json.dumps(value), encoding="utf-8")


def frame(version, request_id, operation, payload):
    return json.dumps({"schemaVersion": version, "requestId": request_id,
                       "operation": operation, "payload": payload}).encode() + b"\n"


def exchange(endpoint, request):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
        stream.settimeout(10)
        stream.connect(str(endpoint))
        stream.sendall(request)
        with stream.makefile("rb") as reply:
            return json.loads(reply.readline(1024 * 1024 + 1))


@contextmanager
def service(executable, root, endpoint):
    environment = os.environ.copy()
    for name in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY"):
        environment.pop(name, None)
    with subprocess.Popen([executable, "--test-root", root], env=environment,
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True) as process:
        try:
            def ready():
                if process.poll() is not None:
                    raise RuntimeError(process.stderr.read())
                try:
                    return exchange(endpoint, frame(1, "ready", "snapshot", {}))["ok"]
                except (FileNotFoundError, ConnectionRefusedError):
                    return False

            wait_for(ready, "store socket did not start")
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=3)


def check_foreign_uid(root, endpoint):
    """Exercise default filesystem denial and peer credentials with independently accessible transport."""
    foreign = """
import errno, os, socket, sys
assert os.geteuid() != int(sys.argv[1])
with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as peer:
    peer.settimeout(3)
    try:
        peer.connect(sys.argv[2])
    except PermissionError as exc:
        assert sys.argv[3] == 'filesystem' and exc.errno == errno.EACCES
    else:
        assert sys.argv[3] == 'peer'
        try:
            peer.sendall(sys.argv[4].encode() + b'\\n')
            assert peer.recv(1) == b''
        except (BrokenPipeError, ConnectionResetError):
            pass
print(sys.argv[3] + '-denied')
"""
    run_as = ["sudo", "-n", "-u", "nobody", "--", "/usr/bin/python3", "-c", foreign]

    def denied(gate, data):
        result = subprocess.run([*run_as, str(os.geteuid()), str(endpoint), gate, data.decode().strip()],
                                capture_output=True, text=True, timeout=8, check=True)
        assert result.stdout.strip() == f"{gate}-denied", result.stdout

    snapshot = frame(1, "other-read", "snapshot", {})
    assert stat.S_IMODE(endpoint.parent.stat().st_mode) == 0o700
    assert stat.S_IMODE(endpoint.stat().st_mode) == 0o600
    denied("filesystem", snapshot)
    # Grant transport access for this temporary socket so SO_PEERCRED is tested independently.
    original = [(path, stat.S_IMODE(path.stat().st_mode)) for path in (root, endpoint.parent, endpoint)]
    try:
        root.chmod(0o711)
        endpoint.parent.chmod(0o711)
        endpoint.chmod(0o666)
        denied("peer", snapshot)
        denied("peer", frame(1, "other-write", "enqueue", {"appId": APP, "action": "install"}))
    finally:
        for path, mode in reversed(original):
            path.chmod(mode)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--foreign-peer", action="store_true", help="verify a different UID using sudo -n -u nobody on Linux")
    args = parser.parse_args()
    if args.foreign_peer and sys.platform != "linux":
        parser.error("--foreign-peer is a Linux acceptance check")
    executable = (args.bin_dir / "forge-store-service").resolve(strict=True)
    client = (args.bin_dir / "forge-store-ctl").resolve(strict=True)

    with tempfile.TemporaryDirectory(prefix="fsi-", dir="/tmp") as scratch:
        root = Path(scratch).resolve()
        seed(root)
        endpoint = root / "runtime/store.sock"

        def ctl(*command):
            result = subprocess.run([client, "--socket", endpoint, *command], check=True,
                                    capture_output=True, text=True, timeout=12)
            return json.loads(result.stdout)

        def provider_jobs():
            return json.loads((root / "provider/jobs.json").read_bytes())

        def job_state(job_id, expected):
            return any(job["id"] == job_id and job["state"] == expected for job in ctl("snapshot")["jobs"])

        with service(executable, root, endpoint):
            catalogue = ctl("catalogue")
            assert [entry["id"] for entry in catalogue["entries"]] == [APP]
            legacy = exchange(endpoint, frame(1, "ui-1", "snapshot", {}))
            assert legacy["schemaVersion"] == 1 and legacy["requestId"] == "ui-1" and legacy["ok"]
            assert legacy["result"]["catalogue"] == catalogue
            assert legacy["result"]["backends"]["compatforge"]["available"]
            denied = exchange(endpoint, frame(99, "new-version", "enqueue", {"appId": APP, "action": "install"}))
            assert (denied["schemaVersion"], denied["requestId"], denied["ok"], denied["error"]["code"]) == (
                1, "new-version", False, "unsupported-version")
            if args.foreign_peer:
                check_foreign_uid(root, endpoint)
            assert ctl("snapshot")["jobs"] == [] and provider_jobs() == []

            first = ctl("enqueue", APP, "install")["jobId"]
            wait_for(lambda: provider_jobs() and job_state(first, "running"), "provider did not start the installation")
            duplicate = subprocess.run([executable, "--test-root", root], capture_output=True, timeout=4)
            assert duplicate.returncode != 0 and job_state(first, "running")
            conflict = exchange(endpoint, frame(1, "old-client", "enqueue", {"appId": APP, "action": "install"}))
            assert conflict["requestId"] == "old-client" and conflict["error"]["code"] == "conflict"
            assert ctl("cancel", first) == {"jobId": first}
            wait_for(lambda: job_state(first, "cancelled"), "the provider cancellation was not recorded")
            second = ctl("retry", first)["jobId"]
            assert second != first
            wait_for(lambda: job_state(second, "succeeded"), "the retry did not finish")
            snapshot = ctl("snapshot")
            assert [(job["id"], job["state"]) for job in snapshot["jobs"]] == [(first, "cancelled"), (second, "succeeded")]
            assert [job["status"] for job in provider_jobs()] == ["cancelled", "succeeded"]
            assert snapshot["installed"] == [{"appId": APP, "backend": "compatforge", "version": "1", "canRollback": False}]

        with service(executable, root, endpoint):
            recovered = ctl("snapshot")
            assert recovered["jobs"] == snapshot["jobs"] and recovered["installed"] == snapshot["installed"]

        print(json.dumps({"platform": sys.platform, "architecture": os.uname().machine, "qtStarted": False,
                          "catalogueAppId": APP, "version99": "unsupported-version",
                          "foreignUid": "filesystem-and-peer-denied" if args.foreign_peer else "not-checked",
                          "secondWriter": "rejected", "legacyV1": "snapshot-and-correlated-conflict",
                          "cancelledJobId": first, "retryJobId": second, "terminalStates": ["cancelled", "succeeded"],
                          "restartReadback": "same-two-jobs-and-installed-state"}))


if __name__ == "__main__":
    main()
