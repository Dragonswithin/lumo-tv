"""Wake the existing Python 2.7 WebSocket loop on local queue activity."""


def serveforever(self):
    def original(self):
        # The builder inserts the stock loop with the corrected queue guard.
        raise AssertionError

    q = settings.Q
    try:
        import fcntl
        import posix
        from select import error as select_error
        reader, writer = posix.pipe()
    except (ImportError, OSError):
        return original(self)

    try:
        for fd in (reader, writer):
            fcntl.fcntl(fd, fcntl.F_SETFD, fcntl.FD_CLOEXEC)
            fcntl.fcntl(fd, fcntl.F_SETFL, posix.O_NONBLOCK)
        select([reader], [], [], 0)
    except (IOError, OSError, ValueError, select_error, AttributeError):
        posix.close(writer)
        posix.close(reader)
        return original(self)

    try:
        # Queue.put invokes _put under the queue mutex. Only the transition
        # from empty to nonempty needs to interrupt the wait.
        def enqueue(item):
            put(item)
            if len(q.queue) == 1:
                try:
                    posix.write(writer, b"1")
                except OSError:
                    pass  # Already readable, or covered by the bounded wait.

        def wait(read, write, errors, timeout=None):
            ready, writable, failed = select(read + [reader], write, errors, 1.0)
            if reader in ready:
                ready.remove(reader)
                try:
                    posix.read(reader, 4096)
                except OSError:
                    pass
            return ready, writable, failed

        # Keep select local to this server. Other sockets and other queue
        # instances continue to use the vendor code unchanged.
        run = type(original)(original.func_code, dict(globals(), select=wait))
        with q.mutex:
            installed = '_put' not in vars(q)
            if installed:
                put = q._put
                q._put = enqueue
        if installed:
            try:
                return run(self)
            finally:
                with q.mutex:
                    if q._put is enqueue:
                        del q._put
    finally:
        posix.close(writer)
        posix.close(reader)
    return original(self)
