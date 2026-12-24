"""Start a present (Python) server on the invented PC of `fake-pc.json`, without network.

Used by `record.mjs`, in a test VM. The server's own code runs unchanged; only what
touches the machine answers from the invented facts, so a recording does not depend
on the VM, the day or the network.
"""
import json
import os
import shutil
import socket
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PC = json.loads((HERE.parent / "fake-pc.json").read_text(encoding="utf-8"))
LOOPBACK = {"127.0.0.1", "::1", "localhost", "", None}


def refuse_network() -> None:
    """Every address but this machine's fails as on a PC with no network."""
    real_connect, real_lookup = socket.socket.connect, socket.getaddrinfo

    def connect(self, address):
        if self.family in (socket.AF_INET, socket.AF_INET6) and address[0] not in LOOPBACK:
            raise OSError(101, "Network is unreachable")
        return real_connect(self, address)

    def lookup(host, *args, **kwargs):
        name = host.decode() if isinstance(host, bytes) else host
        if name in LOOPBACK:
            return real_lookup(host, *args, **kwargs)
        if name == PC["hostname"]:
            return real_lookup(PC["ip"], *args, **kwargs)
        raise socket.gaierror(-2, "Name or service not known")

    socket.socket.connect = connect
    socket.getaddrinfo = lookup


def main() -> None:
    refuse_network()
    socket.gethostname = lambda: PC["hostname"]
    usage = PC["disk"]
    shutil.disk_usage = lambda _path: shutil._ntuple_diskusage(usage["total"], usage["used"], usage["free"])
    sys.path.insert(0, os.environ["GAMECORE_PATH"])
    if sys.platform == "win32":
        import invented_windows as invented
    else:
        import invented_linux as invented
    invented.install(PC)

    import uvicorn
    from backend import main as server
    # asyncio's own loop: uvloop looks names up by itself, past `refuse_network`.
    # On Windows that loop is chosen by uvicorn, as in the installed edition.
    loop = "auto" if sys.platform == "win32" else "asyncio"
    uvicorn.run(server.app, host="127.0.0.1", port=int(os.environ["GAMECORE_BACKEND_PORT"]),
                loop=loop, log_level="warning")


if __name__ == "__main__":
    main()
