"""Deterministic queue checks under the release's CPython 2.7 and QEMU."""

import marshal
import posix
import select as polling
import thread


def method(folder, module, owner, name):
    """Read one method without running the module's startup code."""
    with open('/' + folder + '/' + module + '.pycdata', 'rb') as f:
        root = marshal.load(f)

    def child(parent, target):
        found, = [c for c in parent.co_consts
                  if type(c) is type(root) and c.co_name == target]
        return found

    code = child(child(root, owner), name)
    return type(lambda: None)(code, globals())


class Idle(object):
    """Stop the worker as it goes to sleep, then repeat the stop."""
    _dispatch = method('out', 'workers', 'EventConsumer', '_dispatch')
    stop = method('out', 'workers', 'EventConsumer', 'stop')

    def __init__(self):
        self._cv = self._event_queue = self._logger = self._stopper = self
        self._is_running = True
        self.calls = []

    def __enter__(self):
        return self

    def __exit__(self, *args):
        pass

    def empty(self):
        return True

    def wait(self):
        self.calls.append('wait')
        self.stop()

    def notify(self):
        self.calls.append('notify')

    def _clean_up(self):
        self.calls.append('cleanup')

    def set(self):
        self.calls.append('stopped')

    def debug(self, message):
        pass


class Done(BaseException):
    pass


class Queue(object):
    def __init__(self):
        self.mutex = thread.allocate_lock()
        self.queue = []
        self.inserted = False

    def _put(self, item):
        self.queue.append(item)

    def empty(self):
        with self.mutex:
            snapshot = not self.queue
            # Force the producer's exact timing after the empty snapshot
            # but before the server uses its result. No wall clock race.
            if not self.inserted:
                self.inserted = True
                self._put(1)
            return snapshot

    def get(self):
        return self.queue.pop(0)

    get_nowait = get


class Client(object):
    def __init__(self, connected):
        self.Q = Queue()
        self.connections = {1: self} if connected else {}
        self.listeners = []
        self.received = []
        self.selectInterval = 0.01
        self.calls = 0

    def sendMessage(self, item):
        self.received.append(item)


def select(readers, writers, errors, timeout):
    if timeout == 0:
        return polling.select(readers, writers, errors, 0)
    settings.calls += 1
    if timeout == 0.01 or settings.calls > 1:
        raise Done()
    # A single queued message must wake an otherwise idle listener.
    assert timeout == 1.0 and len(readers) == 1
    ready = polling.select(readers, writers, errors, 0)
    assert ready[0] == readers and not any(ready[1:])
    return ready


def check_listener(folder, connected, expected):
    global settings
    settings = Client(connected)
    loop = method(folder, 'websocket', 'RESTWebSocketServer', 'serveforever')
    before = len(posix.listdir('/proc/self/fd'))
    try:
        loop(settings)
    except Done:
        pass
    assert settings.received == expected
    assert '_put' not in vars(settings.Q)
    assert len(posix.listdir('/proc/self/fd')) == before


worker = Idle()
worker._dispatch()
worker.stop()
assert worker.calls == ['wait', 'notify', 'cleanup', 'stopped']
check_listener('lab', True, [])
check_listener('out', True, [1])
check_listener('out', False, [])
print('Verified cloud wake and shutdown, connected delivery and no-client discard.')
