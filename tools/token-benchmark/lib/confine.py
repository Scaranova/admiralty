#!/usr/bin/python3 -I
"""Write confinement by the kernel (Landlock): a process and all it starts can change files only below the given
folders, cannot signal processes outside, and cannot connect to the live instance. A system call filter (seccomp)
closes Unix sockets, which Landlock leaves open: Docker, systemd, D-Bus, the keyring and the other claude sessions of
the machine are behind them. Needs no root, cannot be undone.

    confine.py FOLDER... -- COMMAND ARG...

Reading stays possible everywhere: this protects the machine from a run, it does not hide the machine from it.
Not covered: the mode and times of files that exist.
"""

import ctypes
import os
import platform
import signal
import struct
import sys

LIVE_PORT = 7341
CREATE, ADD, RESTRICT = 444, 445, 446      # the system calls, the same on every architecture
WRITE_FILE, TRUNCATE = 1 << 1, 1 << 14
# remove dir, remove file, make char, dir, regular, socket, fifo, block, symlink; move between folders
CHANGE_FOLDER = sum(1 << bit for bit in range(4, 14))
CONNECT_TCP, SCOPE_SIGNAL = 1 << 1, 1 << 1
DEVICES = ("/dev/null", "/dev/zero", "/dev/full", "/dev/tty", "/dev/ptmx", "/dev/pts")

# Per architecture: its number for the kernel, and its system calls socket and io_uring_setup.
MACHINES = {"x86_64": (0xC000003E, 41, 425, 53), "aarch64": (0xC00000B7, 198, 425, 199)}
AF_UNIX, EPERM, ENOSYS = 1, 1, 38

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
        return platform.machine() in MACHINES and _call(CREATE, None, ctypes.c_size_t(0), 1) >= 6      # 6 brought the signal scope
    except OSError:
        return False


def tie(parent: int) -> None:
    """End this process when `parent`, which started it, is killed outright."""
    _libc.prctl(1, signal.SIGTERM)
    if os.getppid() != parent:
        os._exit(1)


class _Program(ctypes.Structure):
    _fields_ = [("length", ctypes.c_ushort), ("steps", ctypes.c_char_p)]


def _close_unix_sockets() -> None:
    """No new Unix socket. Pairs (socketpair) work only as streams or sequenced packets, which cannot send anywhere else: a
    datagram (or raw) one could still send to a named socket. io_uring could open one unseen by the
    filter, so it looks absent, which programs expect. Calls in another machine's numbering are refused."""
    machine, socket, uring, socketpair = MACHINES[platform.machine()]
    load, mask, equal, above, give = 0x20, 0x54, 0x15, 0x35, 0x06
    refuse = 0x00050000
    steps = [(load, 0, 0, 4), (equal, 1, 0, machine), (give, 0, 0, refuse | EPERM),
             (load, 0, 0, 0), (above, 0, 1, 0x40000000), (give, 0, 0, refuse | EPERM),
             (equal, 0, 1, uring), (give, 0, 0, refuse | ENOSYS),
             # socketpair: the type without its flags, 1 stream and 5 sequenced packets pass.
             (equal, 0, 6, socketpair), (load, 0, 0, 24), (mask, 0, 0, 0xF), (equal, 2, 0, 1), (equal, 1, 0, 5),
             (give, 0, 0, refuse | EPERM), (give, 0, 0, 0x7FFF0000),
             (equal, 0, 3, socket), (load, 0, 0, 16), (equal, 0, 1, AF_UNIX), (give, 0, 0, refuse | EPERM),
             (give, 0, 0, 0x7FFF0000)]
    program = _Program(len(steps), b"".join(struct.pack("HBBI", *step) for step in steps))
    if _libc.prctl(22, 2, ctypes.byref(program), 0, 0):
        raise OSError(ctypes.get_errno(), "seccomp")


def apply(folders, network: bool = True) -> None:
    """Confine this process, for good. `network`: also close the way to the live instance and
    Unix sockets (once is enough, it is inherited)."""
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
    if network:
        _close_unix_sockets()
    _call(RESTRICT, rules, 0)
    os.close(rules)


if __name__ == "__main__":
    cut = sys.argv.index("--")
    apply(sys.argv[1:cut])
    os.execvp(sys.argv[cut + 1], sys.argv[cut + 1:])
