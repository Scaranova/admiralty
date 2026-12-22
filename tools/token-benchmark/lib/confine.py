#!/usr/bin/python3 -I
"""Write confinement by the kernel (Landlock): a process and all it starts can change files only below the given
folders, cannot signal processes outside, and cannot connect to the live instance. Needs no root, cannot be undone.

    confine.py FOLDER... -- COMMAND ARG...

Reading stays possible everywhere: this protects the machine from a run, it does not hide the machine from it.
Not covered by Landlock: chmod and times of files that exist, and services reached through a Unix socket.
"""

import ctypes
import os
import struct
import sys

LIVE_PORT = 7341
CREATE, ADD, RESTRICT = 444, 445, 446      # the system calls, the same on every architecture
WRITE_FILE, TRUNCATE = 1 << 1, 1 << 14
# remove dir, remove file, make char, dir, regular, socket, fifo, block, symlink; move between folders
CHANGE_FOLDER = sum(1 << bit for bit in range(4, 14))
CONNECT_TCP, SCOPE_SIGNAL = 1 << 1, 1 << 1
DEVICES = ("/dev/null", "/dev/zero", "/dev/full", "/dev/tty", "/dev/ptmx", "/dev/pts")

_libc = ctypes.CDLL(None, use_errno=True)
_libc.syscall.restype = ctypes.c_long


def _call(*args) -> int:
    result = _libc.syscall(*args)
    if result < 0:
        number = ctypes.get_errno()
        raise OSError(number, f"landlock: {os.strerror(number)}")
    return result


def available() -> bool:
    try:
        return _call(CREATE, None, ctypes.c_size_t(0), 1) >= 6      # 6 brought the signal scope
    except OSError:
        return False


def apply(folders, network: bool = True) -> None:
    """Confine this process, for good. `network`: also close the way to the live instance (once is enough, it is inherited)."""
    attributes = struct.pack("QQQ", WRITE_FILE | TRUNCATE | CHANGE_FOLDER, CONNECT_TCP if network else 0, SCOPE_SIGNAL)
    rules = _call(CREATE, attributes, ctypes.c_size_t(len(attributes)), 0)
    for path in (*folders, *DEVICES):
        try:
            where = os.open(path, os.O_PATH | os.O_CLOEXEC)
        except FileNotFoundError:
            continue
        rights = WRITE_FILE | TRUNCATE | (CHANGE_FOLDER if os.path.isdir(path) else 0)
        _call(ADD, rules, 1, struct.pack("=Qi", rights, where), 0)
        os.close(where)
    if network:
        # Landlock only knows what is allowed: every port but one.
        syscall, one = _libc.syscall, ctypes.create_string_buffer(16)
        for port in range(65536):
            if port != LIVE_PORT:
                struct.pack_into("QQ", one, 0, CONNECT_TCP, port)
                if syscall(ADD, rules, 2, one, 0) < 0:
                    raise OSError(ctypes.get_errno(), "landlock: port rule")
    if _libc.prctl(38, 1, 0, 0, 0):      # no new privileges: also the end of sudo
        raise OSError(ctypes.get_errno(), "no_new_privs")
    _call(RESTRICT, rules, 0)
    os.close(rules)


if __name__ == "__main__":
    cut = sys.argv.index("--")
    apply(sys.argv[1:cut])
    os.execvp(sys.argv[cut + 1], sys.argv[cut + 1:])
