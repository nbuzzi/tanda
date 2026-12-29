"""Starts a PostgreSQL of its own in a new folder, runs a command with it, and takes everything away again.

usage: python3 tools/postgres.py COMMAND...        such as: python3 tools/postgres.py cargo test -p tanda-db

The command finds its address in TANDA_TEST_POSTGRES. The tests with PostgreSQL run only when that is set, and never with a database that
is there already. The server listens on this computer alone, at a free port, asks for a password, and has a certificate for `localhost`:
TANDA_TEST_POSTGRES_ROOT is the file with who signed it. The programs `initdb` and `postgres` are looked for in the PATH and in the
folders of the usual packages; PG_BIN says another one.
"""
import glob
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

USER, PASSWORD = "tester", "p@ss word:1/ñ"
IN_ADDRESS = "p%40ss%20word%3A1%2F%C3%B1"


def programs() -> Path | None:
    places = [os.environ.get("PG_BIN", ""), os.path.dirname(shutil.which("initdb") or "")]
    places += sorted(glob.glob("/usr/lib/postgresql/*/bin") + glob.glob("/opt/homebrew/opt/postgresql*/bin") + glob.glob("C:/Program Files/PostgreSQL/*/bin"), reverse=True)
    for place in places:
        if place and any((Path(place) / name).exists() for name in ["initdb", "initdb.exe"]):
            return Path(place)
    return None


def another_user() -> list[str]:
    """PostgreSQL refuses to run as root, so root needs the user that its packages make."""
    return ["runuser", "-u", "postgres", "--"] if hasattr(os, "geteuid") and os.geteuid() == 0 else []


def certificate(folder: Path) -> None:
    def openssl(*args: str) -> None:
        subprocess.run(["openssl", *args], cwd=folder, check=True, capture_output=True)

    (folder / "names").write_text("subjectAltName=DNS:localhost\n")
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "root.key", "-out", "root.crt", "-days", "2", "-subj", "/CN=tests of tanda")
    openssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=localhost")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "root.crt", "-CAkey", "root.key", "-CAcreateserial", "-out", "server.crt", "-days", "2", "-extfile", "names")
    os.chmod(folder / "server.key", 0o600)


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main() -> int:
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        print(__doc__.strip())
        return 2
    bin, other = programs(), another_user()
    if bin is None:
        print("postgres: initdb is not on this computer, so the command runs without a database", file=sys.stderr)
        return subprocess.run(sys.argv[1:]).returncode
    with tempfile.TemporaryDirectory(prefix="tanda-postgres-") as name:
        folder = Path(name)
        (folder / "password").write_text(PASSWORD + "\n", encoding="utf-8")
        certificate(folder)
        if other:
            for path in [folder, *folder.iterdir()]:
                shutil.chown(path, "postgres")
        data, port = folder / "data", free_port()
        quiet = {"stdout": subprocess.DEVNULL, "cwd": folder}
        subprocess.run([*other, bin / "initdb", "-D", data, "-U", USER, "--pwfile", folder / "password", "-A", "scram-sha-256", "-E", "UTF8", "--locale=C", "-N"], check=True, **quiet)
        rules = "local all all scram-sha-256\nhost all old 127.0.0.1/32 md5\nhost all plain 127.0.0.1/32 password\nhostssl all all all scram-sha-256\nhost all all all scram-sha-256\n"
        subprocess.run([*other, "sh", "-c", f"cat > {data}/pg_hba.conf"], input=rules.encode(), check=True, **quiet)
        settings = {"port": port, "listen_addresses": "localhost", "unix_socket_directories": "" if os.name == "nt" else folder, "ssl": "on", "ssl_cert_file": folder / "server.crt", "ssl_key_file": folder / "server.key", "fsync": os.environ.get("TANDA_TEST_FSYNC", "off"), "max_connections": 60, "log_min_messages": "fatal", "timezone": "America/New_York"}
        server = subprocess.Popen([*other, bin / "postgres", "-D", data, *(part for k, v in settings.items() for part in ("-c", f"{k}={v}"))], stdout=subprocess.DEVNULL, stderr=open(folder / "log", "wb"), cwd=folder)
        try:
            for _ in range(200):
                ready = subprocess.run([bin / "pg_isready", "-q", "-h", "localhost", "-p", str(port)]).returncode == 0
                if ready or server.poll() is not None:
                    break
                time.sleep(0.05)
            if not ready:
                print((folder / "log").read_text(errors="replace"), file=sys.stderr)
                return 1
            root = folder / "root.crt"
            os.chmod(folder, 0o755)
            os.chmod(root, 0o644)
            environment = {**os.environ, "TANDA_TEST_POSTGRES": f"postgres://{USER}:{IN_ADDRESS}@localhost:{port}/postgres", "TANDA_TEST_POSTGRES_ROOT": str(root)}
            return subprocess.run(sys.argv[1:], env=environment).returncode
        finally:
            server.terminate()
            server.wait()


if __name__ == "__main__":
    sys.exit(main())
