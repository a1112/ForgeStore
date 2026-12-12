#!/usr/bin/env python3
"""Verify the production Qt window and client against one isolated Linux service."""

import argparse
from contextlib import closing
import csv
import io
import json
import os
from pathlib import Path
import socket
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageOps
from Xlib import X, Xatom, display, error, protocol

from verify_store_ipc import APP, seed, service, wait_for


def visible_window(connection, pid):
    pid_property = connection.intern_atom("_NET_WM_PID")
    for window in connection.screen().root.query_tree().children:
        try:
            owner = window.get_full_property(pid_property, Xatom.CARDINAL)
            if owner and owner.value[0] == pid and window.get_attributes().map_state == X.IsViewable:
                return window
        except error.BadWindow:
            continue
    return None


def window_title(connection, window):
    value = window.get_full_property(connection.intern_atom("_NET_WM_NAME"), X.AnyPropertyType)
    return value.value.decode("utf-8") if value else window.get_wm_name()


def capture(window):
    geometry = window.get_geometry()
    width, height = geometry.width, geometry.height
    pixels = window.get_image(0, 0, width, height, X.ZPixmap, 0xFFFFFFFF)
    if pixels.depth != 24 or len(pixels.data) != width * height * 4:
        raise RuntimeError("expected a 24-bit Xvfb screen with 32-bit BGRX pixels")
    return Image.frombytes("RGB", (width, height), pixels.data, "raw", "BGRX")


def read_words(image):
    scan = image.resize((image.width * 2, image.height * 2))
    buffer = io.BytesIO()
    scan.save(buffer, format="PNG")
    recognized = subprocess.run(["tesseract", "stdin", "stdout", "-l", "eng", "--psm", "11", "tsv"],
                                input=buffer.getvalue(), capture_output=True, check=True, timeout=6)
    return [word for word in csv.DictReader(io.StringIO(recognized.stdout.decode()), delimiter="\t")
            if word["text"].strip()]


def click(window, x, y):
    subprocess.run(["xdotool", "mousemove", "--window", str(window.id), str(x), str(y), "click", "1"],
                   check=True, timeout=4)


def click_word(window, image, label, bounds):
    # Read the dark text on the light controls separately from the body text.
    words = read_words(image.crop(bounds).convert("L"))
    found = [word for word in words if word["text"].strip().casefold() == label.casefold()]
    if len(found) != 1:
        raise RuntimeError(f"expected one visible {label!r} control, read {[word['text'] for word in words]!r}")
    word = found[0]
    click(window, bounds[0] + (2 * int(word["left"]) + int(word["width"])) // 4,
          bounds[1] + (2 * int(word["top"]) + int(word["height"])) // 4)


def request_window_close(connection, window):
    wm_protocols = connection.intern_atom("WM_PROTOCOLS")
    delete_window = connection.intern_atom("WM_DELETE_WINDOW")
    assert delete_window in window.get_wm_protocols(), "the product window does not advertise WM_DELETE_WINDOW"
    message = protocol.event.ClientMessage(window=window, client_type=wm_protocols,
                                           data=(32, [delete_window, X.CurrentTime, 0, 0, 0]))
    window.send_event(message, event_mask=0, propagate=False)
    connection.sync()


def peer_pid(endpoint):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
        stream.connect(str(endpoint))
        pid, uid, _gid = struct.unpack("3i", stream.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        assert uid == os.geteuid(), (pid, uid)
        return pid


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--ui", type=Path, required=True)
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    if sys.platform != "linux" or not os.environ.get("DISPLAY") or not os.environ.get("XAUTHORITY"):
        parser.error("run on Linux with xvfb-run and a 24-bit screen")

    product_ui = args.ui.resolve(strict=True)
    executable = (args.bin_dir / "forge-store-service").resolve(strict=True)
    client = (args.bin_dir / "forge-store-ctl").resolve(strict=True)
    started = time.monotonic()
    evidence = []

    def record(step, **fields):
        evidence.append({"event": step, "elapsedMs": round((time.monotonic() - started) * 1000), **fields})

    with tempfile.TemporaryDirectory(prefix="fsui-", dir="/tmp") as directory:
        root = Path(directory).resolve()
        seed(root)
        actual_endpoint = root / "runtime/store.sock"
        runtime = root / "xdg"
        runtime.mkdir(mode=0o700)
        # The fixture service keeps its existing path. The UI and CLI resolve the normal product path.
        (runtime / "forge-store").symlink_to(actual_endpoint.parent, target_is_directory=True)
        endpoint = runtime / "forge-store/store.sock"
        env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime), QT_QPA_PLATFORM="xcb",
                   FORGE_STORE_SOFTWARE_RENDER="1", QT_SCALE_FACTOR="1")
        client_env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime))
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"):
            client_env.pop(key, None)

        def ctl(*command):
            result = subprocess.run([client, *command], env=client_env, capture_output=True,
                                    text=True, check=True, timeout=12)
            return json.loads(result.stdout)

        with service(executable, root, actual_endpoint) as backend:
            inode = endpoint.stat().st_ino
            assert endpoint.resolve(strict=True) == actual_endpoint and peer_pid(endpoint) == backend.pid
            record("service-ready", servicePid=backend.pid, socketInode=inode, socket=str(endpoint))

            with (root / "qt.log").open("w+") as qt_log, closing(display.Display()) as connection:
                with subprocess.Popen([product_ui], env=env, stdout=qt_log, stderr=qt_log) as ui:
                    try:
                        def find_window():
                            if ui.poll() is not None:
                                raise RuntimeError(f"ForgeStore Qt exited with code {ui.returncode}")
                            return visible_window(connection, ui.pid)

                        window = wait_for(find_window, "the product Qt window did not map")
                        record("qt-window-opened", uiPid=ui.pid, windowId=hex(window.id),
                               title=window_title(connection, window))
                        subprocess.run(["xdotool", "windowfocus", "--sync", str(window.id)], check=True, timeout=4)
                        click(window, window.get_geometry().width - 155, 35)
                        subprocess.run(["xdotool", "key", "Down", "Return"], check=True, timeout=4)
                        wait_for(lambda: window_title(connection, window) == "Forge Store", "the English display did not activate")

                        def wait_for_render(*labels):
                            last_text = ""

                            def rendered():
                                nonlocal last_text
                                image = capture(window)
                                words = read_words(ImageOps.autocontrast(ImageOps.invert(image.convert("L"))))
                                last_text = " ".join(word["text"].strip() for word in words)
                                if all(label.casefold() in last_text.casefold() for label in labels):
                                    return image, last_text
                                return None

                            try:
                                return wait_for(rendered, f"Qt did not render {labels!r}")
                            except TimeoutError as failure:
                                raise RuntimeError(f"{failure}; last recognized text: {last_text!r}") from failure

                        catalogue_image, catalogue_text = wait_for_render("IPC test application", "Local synthetic data")
                        record("qt-catalogue-rendered", operation="snapshot", renderedText=catalogue_text)
                        click_word(window, catalogue_image, "Install",
                                   (catalogue_image.width - 148, 272, catalogue_image.width - 56, 306))
                        record("qt-install-clicked", operation="enqueue", appId=APP, action="install")
                        provider_state = root / "provider/jobs.json"
                        [provider_job] = wait_for(lambda: json.loads(provider_state.read_bytes()),
                                                  "the Qt install action did not reach the isolated provider")
                        assert provider_job["applicationId"] == APP and provider_job["status"] == "running"
                        click_word(window, catalogue_image, "Queue", (32, 199, 193, 232))
                        image, queue_text = wait_for_render("IPC test application", "Running")
                        if args.screenshot:
                            image.save(args.screenshot)

                        # Capture the ID before closing without issuing a second client request.
                        state_file = root / "state/jobs.sqlite"
                        with closing(sqlite3.connect(state_file.as_uri() + "?mode=ro", uri=True)) as db:
                            [(job_id, state)] = db.execute("SELECT id, state FROM jobs WHERE app_id=?", (APP,)).fetchall()
                        assert state == "running" and peer_pid(endpoint) == backend.pid and endpoint.stat().st_ino == inode
                        record("qt-job-running", jobId=job_id, providerJobId=provider_job["id"], renderedText=queue_text,
                               servicePid=backend.pid, socketInode=inode)

                        request_window_close(connection, window)
                        assert ui.wait(timeout=8) == 0, ui.returncode
                        assert visible_window(connection, ui.pid) is None
                        record("qt-window-closed", uiPid=ui.pid, exitCode=ui.returncode, method="WM_DELETE_WINDOW")
                    except Exception:
                        qt_log.seek(0)
                        print(qt_log.read()[-6000:], file=sys.stderr)
                        raise
                    finally:
                        if ui.poll() is None:
                            ui.terminate()
                            try:
                                ui.wait(timeout=4)
                            except subprocess.TimeoutExpired:
                                ui.kill()
                                ui.wait(timeout=4)

            assert backend.poll() is None and peer_pid(endpoint) == backend.pid and endpoint.stat().st_ino == inode
            catalogue = ctl("catalogue")
            assert [app["id"] for app in catalogue["entries"]] == [APP]
            [readback] = ctl("snapshot")["jobs"]
            assert (readback["id"], readback["appId"], readback["state"]) == (job_id, APP, "running")
            record("cli-read-after-close", servicePid=backend.pid, socketInode=inode, catalogueAppId=APP, job=readback)

            assert ctl("cancel", job_id) == {"jobId": job_id}
            wait_for(lambda: ctl("snapshot")["jobs"][0]["state"] == "cancelled",
                     "the independent client could not cancel the job created by Qt")
            [cancelled_provider_job] = json.loads(provider_state.read_bytes())
            assert cancelled_provider_job == {**provider_job, "status": "cancelled"}
            assert backend.poll() is None and peer_pid(endpoint) == backend.pid and endpoint.stat().st_ino == inode
            record("cli-job-cancelled", servicePid=backend.pid, socketInode=inode, jobId=job_id, state="cancelled",
                   providerJobId=cancelled_provider_job["id"], providerState=cancelled_provider_job["status"])

    print(json.dumps(evidence, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
