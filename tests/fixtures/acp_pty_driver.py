#!/usr/bin/env python3
"""Driver PTY para BEG-080: ejecuta `begira acp` como sesión de
pseudoterminal en primer plano (controlling terminal propia), le
envía Ctrl-C (\x03) al ver la propuesta del agente y vuelca todo lo
que Begira escribió en la PTY a stdout, terminando con una línea
`__EXIT__=<código>`. Argumentos: bin stub log [mode].

El stub agente (otro proceso, hijo de Begira) registra en `log`
cada método que recibe: el diálogo completo queda ahí y en stdout.
"""

import errno
import fcntl
import os
import sys
import termios
import time


def main():
    bin_path, stub_path, log_path = sys.argv[1:4]
    mode = sys.argv[4] if len(sys.argv) > 4 else "cancel"
    master, slave = os.openpty()
    pid = os.fork()
    if pid == 0:
        os.close(master)
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
        os.dup2(slave, 0)
        os.dup2(slave, 1)
        os.dup2(slave, 2)
        if slave > 2:
            os.close(slave)
        os.execv(
            bin_path,
            [
                bin_path,
                "acp",
                "--prompt",
                "explica el fallo",
                "--timeout-ms",
                "5000",
                "--",
                "python3",
                stub_path,
                "mode=" + mode,
                "log=" + log_path,
            ],
        )
        os._exit(127)
    os.close(slave)
    flags = fcntl.fcntl(master, fcntl.F_GETFL)
    fcntl.fcntl(master, fcntl.F_SETFL, flags | os.O_NONBLOCK)
    buf = b""
    sent = False
    status = None
    deadline = time.time() + 10
    while time.time() < deadline:
        try:
            data = os.read(master, 4096)
            if data:
                buf += data
        except BlockingIOError:
            pass
        except OSError as exc:
            if exc.errno == errno.EIO:
                break
            raise
        if not sent and b"Trabajando" in buf:
            os.write(master, b"\x03")
            sent = True
        wpid, st = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            status = st
            time.sleep(0.2)
            try:
                while True:
                    data = os.read(master, 4096)
                    if not data:
                        break
                    buf += data
            except OSError:
                pass
            break
        time.sleep(0.02)
    else:
        os.kill(pid, 9)
        _, status = os.waitpid(pid, 0)
    try:
        os.close(master)
    except OSError:
        pass
    code = os.waitstatus_to_exitcode(status) if status is not None else -1
    sys.stdout.buffer.write(buf)
    if not buf.endswith(b"\n"):
        sys.stdout.write("\n")
    sys.stdout.write("__EXIT__=%d\n" % code)
    sys.stdout.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
