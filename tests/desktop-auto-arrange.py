"""Drive the Linux GUI with Xvfb, xdotool and a local Umbriel IPC fixture.

Run under a 2000x1100 Xvfb display with a built bg_pr3a binary and cc installed:
    python3 tests/desktop-auto-arrange.py target/debug/bg_pr3a cold
Other cases: warm, selected, timeout, ipc, off, cancel.
"""

import json
import os
from pathlib import Path
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

binary = Path(sys.argv[1]).resolve()
scenario = sys.argv[2]
selected = (0, 1) if scenario == "selected" else tuple(range(5))
with tempfile.TemporaryDirectory(prefix="bg231-gui-") as temporary:
    root = Path(temporary)
    data = root / "data"
    executable = root / "Telegram"
    subprocess.run(["cc", "-x", "c", "-o", executable, "-"], input=b"#include <unistd.h>\nint main(void){while(1) pause();}", check=True)
    listener = socket.socket(socket.AF_UNIX)
    socket_path = root / "umbriel.sock"
    listener.bind(str(socket_path))
    listener.listen()
    env = dict(os.environ, XDG_RUNTIME_DIR=str(root), UMBRIEL_SOCKET=str(socket_path), WINIT_X11_SCALE_FACTOR="1")
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    def run(*args):
        return subprocess.run([binary, "--data-dir", data, *args], env=env, capture_output=True, text=True, timeout=30)
    run("status").check_returncode()
    profiles = root / "profiles"
    config = data / "config.toml"
    conf = config.read_text().replace('profiles_directory = ""', f'profiles_directory = "{profiles}"').replace('executable = "auto"', f'executable = "{executable}"').replace("umbriel_scrolling = false", "umbriel_scrolling = true")
    if scenario == "off":
        conf = conf.replace("auto_arrange = true", "auto_arrange = false")
    config.write_text(conf)
    for index in range(7):
        profile = profiles / str(index)
        (profile / "tdata").mkdir(parents=True)
        if index != 6:
            with sqlite3.connect(data / "state.db") as db:
                db.execute("INSERT INTO accounts (id,source,title,username,enabled) VALUES (?,?,?,'',?)",
                           (index + 1, str(profile / "local.session"), f"Profile {index + 1:02}", index != 5))
    rows = {}
    workspaces = [dict(id="old", name="Original", output="HDMI-fixture", named=True)]
    focus = None
    columns = []
    calls = []
    faults = []
    visible = 2 if scenario in ("cold", "transient", "cancel") else 4 if scenario == "timeout" else 5
    inject = scenario == "ipc"

    def processes():
        found = {}
        for process in Path("/proc").iterdir():
            try:
                if (process / "exe").readlink() == executable:
                    profile = int((process / "cwd").readlink().name)
                    assert profile not in found, "duplicate process"
                    found[profile] = int(process.name)
            except (OSError, ValueError):
                continue
        return found

    def windows():
        for index, pid in processes().items():
            if index < visible or index == 6:
                rows.setdefault(index, dict(id=f"win-{index}", pid=pid, title="Identical title",
                    workspace="old", output="HDMI-fixture", x=index * 380, y=0, w=350, h=500,
                    parent="", floating=True, minimized=False, column=-1, row=-1))
        return list(rows.values())

    def serve():
        state = {"focus": None}
        while True:
            try:
                stream, _ = listener.accept()
            except OSError:
                return
            with stream:
                try:
                    request = json.loads(stream.makefile().readline())
                    command = request["cmd"]
                    if command == "windows":
                        answer = windows()
                        if scenario == "transient" and len(processes()) == 6 and not calls:
                            attempts = state.get("attempts", 0)
                            state["attempts"] = attempts + 1
                            if attempts == 1:
                                stream.sendall(b'{"incomplete":\n')
                                continue
                            if attempts == 2:
                                answer = [dict(row, id="", w=0) if row["id"] == "win-0" else row for row in answer]
                    elif command == "outputs":
                        answer = [dict(name="HDMI-fixture", enabled=True, focused=True,
                                       usable_area=dict(x=0,y=0,width=1920,height=1080))]
                    elif command == "workspaces":
                        answer = workspaces
                    elif command == "focused-window":
                        answer = state["focus"]
                    else:
                        assert command == "action"
                        action = request["action"]
                        calls.append(action)
                        if inject and action == "window-set-primary-extent":
                            stream.sendall(b'{"err":"test only"}\n')
                            continue
                        row = next((row for row in rows.values() if row["id"] == request.get("window")), None)
                        row = row or state["focus"]
                        assert row is None or row["id"] != "win-6"
                        if action == "window-focus":
                            assert all(index in rows for index in selected), (rows, selected)
                            state["focus"] = row
                        elif action == "window-move-to-workspace-silent":
                            if request["create"]:
                                workspaces.append(dict(id="target", name="BG_PR3A", output="HDMI-fixture", named=True))
                            row["workspace"] = "target"
                        elif action == "window-toggle-floating":
                            row.update(floating=False, row=0, column=len(columns))
                            columns.append(row)
                        elif action == "column-move-to-last":
                            columns.remove(row)
                            columns.append(row)
                            for index, column in enumerate(columns):
                                column["column"] = index
                        elif action == "window-set-primary-extent":
                            row["w"] = round(request["fraction"] * 1920)
                        else:
                            assert action in ("workspace-switch", "workspace-set-layout", "column-set-display", "column-center"), action
                        if columns:
                            x = 0
                            for column in columns:
                                column["x"] = x
                                x += column["w"] + 6
                        answer = None
                    stream.sendall((json.dumps({"ok": answer}) + "\n").encode())
                except Exception as error:
                    faults.append(repr(error))
                    stream.sendall(b'{"err":"fixture"}\n')
    threading.Thread(target=serve, daemon=True).start()

    def wait_for(test, timeout=10):
        until = time.monotonic() + timeout
        while time.monotonic() < until:
            if test():
                return
            time.sleep(.1)
        raise AssertionError((scenario, calls, faults, logs()))

    def logs():
        return "".join(file.read_text() for file in (data / "logs").glob("*.log"))

    def gui_cmd(*args):
        return subprocess.check_output(["xdotool", *map(str,args)], text=True, timeout=15).strip()

    def click(x, y, repeat=1):
        gui_cmd("mousemove", "--window", window, x, y, "click", "--repeat", repeat, 1)

    outside = subprocess.Popen([executable, "-workdir", profiles/"6"], cwd=profiles/"6")
    owned = []
    if scenario in ("warm", "selected"):
        for index in range(5):
            profile = profiles / str(index)
            owned.append(subprocess.Popen([executable, "-workdir", profile], cwd=profile))
    gui = subprocess.Popen([binary, "--data-dir", data], env=env)
    try:
        window = gui_cmd("search", "--sync", "--onlyvisible", "--name", "^BG_PR3A$").splitlines()[0]
        gui_cmd("windowsize", window, 1920, 1080)
        gui_cmd("windowfocus", "--sync", window)
        time.sleep(.3)
        click(120, 125)
        time.sleep(.4)
        if os.getenv("BG231_SCREEN"):
            subprocess.run(["import","-window",window,os.environ["BG231_SCREEN"]],check=True)
        if scenario=="selected":
            click(1350, 658)
            time.sleep(.35)
            gui_cmd("keydown", "Shift_L")
            time.sleep(.15)
            click(1350, 703)
            time.sleep(.35)
            if os.getenv("BG231_SCREEN"):
                subprocess.run(["import","-window",window,os.environ["BG231_SCREEN"]+".selected.png"],check=True)
            gui_cmd("keyup", "Shift_L")
            click(1390, 397)
        else:
            click(1300, 397, 2 if scenario == "cold" else 1)
        wait_for(lambda: f"launch_batch_{len(selected)}" in logs())
        if scenario in ("cold", "transient", "cancel", "timeout"):
            initial = visible
            wait_for(lambda: len(processes()) == 6 and f"window_ready_{initial}_of_5" in logs())
            assert not calls
            assert run("arrange-windows").returncode != 0, "CLI bypassed the desktop lock"
            if scenario=="cancel":
                click(1490, 397)
                wait_for(lambda: "auto_arrange_incomplete" in logs())
            elif scenario=="timeout":
                wait_for(lambda: "auto_arrange_incomplete" in logs(), 23)
                before=processes()
                assert not calls
                visible=5
                wait_for(lambda: len(windows())==6)
                click(1300,397)
                wait_for(lambda: "verified" in logs())
                assert before==processes()
            else:
                time.sleep(.65)
                assert not calls
                if scenario == "transient":
                    assert "readiness_retry_ipc_reply" in logs()
                visible=5
        if scenario=="off":
            wait_for(lambda: "auto_arrange_disabled" in logs())
            assert not calls
            result=run("arrange-windows")
            assert all(row["state"]=="complete" for row in json.loads(result.stdout)), result.stderr
        elif scenario=="ipc":
            wait_for(lambda: "auto_arrange_incomplete" in logs())
            assert "verified" not in logs() and "window-set-primary-extent" in calls
            if os.getenv("BG231_SCREEN"):
                time.sleep(.3)
                subprocess.run(["import","-window",window,os.environ["BG231_SCREEN"]+".error.png"],check=True)
        elif scenario!="cancel":
            wait_for(lambda: "verified" in logs())
        if scenario in ("cold","transient","warm","selected","timeout","off"):
            assert calls.count("workspace-set-layout")==1
            assert [rows[index]["column"] for index in selected]==list(range(len(selected)))
            assert all(rows[index]["workspace"]=="old" for index in rows if index not in selected)
        if scenario=="cancel":
            assert not calls
        assert rows[6]["workspace"]=="old"
        assert 5 not in processes()
        assert not faults, faults
        print(f"PASS {scenario}: GUI / Umbriel IPC fixture", flush=True)
    finally:
        gui.terminate()
        gui.wait(timeout=5)
        for pid in processes().values():
            try: os.kill(pid, 15)
            except ProcessLookupError: pass
        outside.wait(timeout=5)
        for process in owned:
            process.wait(timeout=5)
        listener.close()
