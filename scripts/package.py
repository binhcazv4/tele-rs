"""Build relocatable native archives with verified standalone CPython."""
import argparse
import hashlib
import os
import json
from pathlib import Path
import shutil
import sqlite3
import struct
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory
from urllib.request import urlretrieve

CPYTHON = {
    "linux-x64": (
        "x86_64-unknown-linux-gnu",
        "c74addcd1b033a6e4d60ead3ab47fcc995569027e01d3061c4a934f363c4a0cf",
    ),
    "windows-x64": (
        "x86_64-pc-windows-msvc",
        "3c8b9b10a933909c98b9916297e2093b24a9c2abaa23df1c2622c2bfe052cb94",
    ),
}
ROOT = Path(__file__).resolve().parent.parent


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def pe_subsystem(path):
    binary = path.read_bytes()
    offset = struct.unpack_from("<I", binary, 0x3C)[0]
    if binary[:2] != b"MZ" or binary[offset:offset + 4] != b"PE\0\0":
        raise ValueError(f"{path.name} is not a Windows executable")
    return struct.unpack_from("<H", binary, offset + 24 + 68)[0]


def session_fixture(path, version):
    with sqlite3.connect(path) as db:
        db.executescript(f"""
            CREATE TABLE version(version INTEGER PRIMARY KEY);
            INSERT INTO version VALUES ({version});
            CREATE TABLE sessions(dc_id INTEGER PRIMARY KEY, server_address TEXT, port INTEGER,
                auth_key BLOB, takeout_id INTEGER);
            CREATE TABLE entities(id INTEGER);
            CREATE TABLE sent_files(id INTEGER);
            CREATE TABLE update_state(id INTEGER);
            INSERT INTO sessions VALUES (2,'127.0.0.1',443,randomblob(256),NULL);
        """)
        if version == 8:
            db.execute("ALTER TABLE sessions ADD COLUMN tmp_auth_key BLOB")
    db.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--platform", choices=CPYTHON, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--cli-binary", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--python-archive", type=Path)
    parser.add_argument("--wheelhouse", type=Path)
    args = parser.parse_args()
    target, digest = CPYTHON[args.platform]
    args.output.mkdir(parents=True, exist_ok=True)
    windows = args.platform.startswith("windows")
    exe = "BG_PR3A.exe" if windows else "bg_pr3a"
    name = f"BG_PR3A-{args.platform}"
    with TemporaryDirectory(prefix="bg-pr3a-package-") as folder:
        work = Path(folder)
        archive = args.python_archive or work / "python.tar.gz"
        if not archive.is_file():
            urlretrieve(
                f"https://github.com/astral-sh/python-build-standalone/releases/download/20251014/"
                f"cpython-3.12.12%2B20251014-{target}-install_only_stripped.tar.gz",
                archive,
            )
        if sha256(archive) != digest:
            raise SystemExit("SHA-256 CPython không khớp")
        with tarfile.open(archive) as package:
            package.extractall(work, filter="data")
        bundle = work / name
        worker = bundle / "worker"
        worker.mkdir(parents=True)
        (work / "python").rename(bundle / "runtime")
        for source, target_name in (
            (args.binary, exe),
            (ROOT / "README.md", "README.md"),
            (ROOT / "CHANGELOG.md", "CHANGELOG.md"),
            (ROOT / "assets/bg_pr3a.svg", "bg_pr3a.svg"),
            (ROOT / "assets/bg_pr3a.png", "bg_pr3a.png"),
            (ROOT / "spec.json", "spec.json"),
            (ROOT / "config/config.example.toml", "config.example.toml"),
            (ROOT / "assets/DejaVu-LICENSE.txt", "DejaVu-LICENSE.txt"),
            (ROOT / "worker/telegram_worker.py", "worker/telegram_worker.py"),
            (ROOT / "worker/requirements.lock", "worker/requirements.lock"),
        ):
            shutil.copy2(source, bundle / target_name)
        if windows:
            cli = args.cli_binary or args.binary.with_name("bg_pr3a-cli.exe")
            shutil.copy2(cli, bundle / "BG_PR3A-cli.exe")
        else:
            shutil.copy2(ROOT / "assets/bg_pr3a.desktop", bundle / "bg_pr3a.desktop")
        command = [sys.executable, "-m", "pip", "install", "--no-build-isolation", "--no-compile",
                   "--no-deps", "--require-hashes", "--target", str(worker / "vendor"),
                   "-r", str(ROOT / "worker/requirements.lock")]
        if args.wheelhouse:
            command.extend(["--no-index", "--find-links", str(args.wheelhouse)])
        subprocess.run(command, check=True)
        check_env = {key: value for key, value in os.environ.items()
                     if key not in {"BG_PR3A_PYTHON", "BG_PR3A_WORKER", "TGMANAGER_PYTHON", "TGMANAGER_WORKER"}}
        extension = "zip" if windows else "gztar"
        output = Path(shutil.make_archive(str(args.output / name), extension, work, name))
        extracted = work / "extracted"
        if windows:
            shutil.unpack_archive(output, extracted)
        else:
            shutil.unpack_archive(output, extracted, filter="data")
        installed = extracted / name
        check = subprocess.run([str(installed / ("BG_PR3A-cli.exe" if windows else exe)), "--data-dir", str(work / "smoke-db"), "doctor"],
                               check=True, cwd=work, env=check_env, capture_output=True, text=True, encoding="utf-8")
        runtime = json.loads(check.stdout)["worker"]["Ok"]
        assert runtime["python"] == "3.12.12" and runtime["version"] == "1.45.0"
        assert runtime["vendor"] and runtime["session_schema"] == 8
        print(f"{name}: CPython {runtime['python']}, Telethon {runtime['version']}, schema {runtime['session_schema']}")
        if windows:
            assert pe_subsystem(installed / exe) == 2, "GUI needs Windows subsystem"
            assert pe_subsystem(installed / "BG_PR3A-cli.exe") == 3, "CLI needs console subsystem"
            assert runtime["console"] is False, "Python worker opened a console"
        for schema in (7, 8):
            source = work / f"Phiên {schema} #100%.session"
            session_fixture(source, schema)
            before = sha256(source)
            cli = installed / ("BG_PR3A-cli.exe" if windows else exe)
            response = subprocess.run([str(cli), "--data-dir", str(work / "smoke-db"), "doctor",
                                       "--session", str(source)], cwd=work, env=check_env, check=True,
                                      capture_output=True, text=True, encoding="utf-8")
            assert json.loads(response.stdout)["worker"]["Ok"]["session_probe"]["valid"]
            assert before == sha256(source), "Session probe changed its source"
        python = installed / ("runtime/python.exe" if windows else "runtime/bin/python3")
        fixture = installed / "worker/test_worker.py"
        shutil.copy2(ROOT / "worker/test_worker.py", fixture)
        subprocess.run([str(python), "-I", "-c",
                        "import sys, unittest; sys.path.insert(0, sys.argv[1]); "
                        "from test_worker import WorkerTests; "
                        "suite = unittest.defaultTestLoader.loadTestsFromTestCase(WorkerTests); "
                        "sys.exit(not unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful())",
                        str(fixture.parent)], cwd=work, env=check_env, check=True)
        (args.output / f"{name}.sha256").write_text(f"{sha256(output)}  {output.name}\n", encoding="ascii", newline="\n")


if __name__ == "__main__":
    main()
