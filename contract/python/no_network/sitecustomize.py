"""Loaded by every Python of a recording, the server's own helpers too: no address but this PC's answers."""
import socket

LOOPBACK = {"127.0.0.1", "::1", "localhost", "", None}
own_names = {}       # this PC's own name and its address, set by `serve.py`
_connect, _connect_ex, _lookup = socket.socket.connect, socket.socket.connect_ex, socket.getaddrinfo


def _refuse(sock, address) -> None:
    if sock.family in (socket.AF_INET, socket.AF_INET6) and address[0] not in LOOPBACK:
        raise OSError(101, "Network is unreachable")


def connect(self, address):
    _refuse(self, address)
    return _connect(self, address)


def connect_ex(self, address):
    _refuse(self, address)
    return _connect_ex(self, address)


def getaddrinfo(host, *args, **kwargs):
    name = host.decode() if isinstance(host, bytes) else host
    if name in LOOPBACK or name in own_names:
        return _lookup(own_names.get(name, host), *args, **kwargs)
    raise socket.gaierror(-2, "Name or service not known")


socket.socket.connect = connect
socket.socket.connect_ex = connect_ex
socket.getaddrinfo = getaddrinfo
