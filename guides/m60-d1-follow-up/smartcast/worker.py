"""EventConsumer methods for the M60-D1 manager's Python 2.7 runtime."""


def stop(self):
    # The dispatch callback can call stop under the same recursive lock.
    with self._cv:
        cleanup = self._is_running
        if cleanup:
            self._is_running = False
            self._cv.notify()
    if cleanup:
        self._clean_up()
    self._logger.debug("Event consuming thread stopped")


def _dispatch(self):
    while True:
        with self._cv:
            # _add_to_queue puts and notifies under this same condition.
            while self._is_running and self._event_queue.empty():
                self._cv.wait()
            if not self._is_running:
                break
            while not self._event_queue.empty():
                self._dispatch_one()
    self._stopper.set()
    self._logger.debug("Exiting dispatching loop...")
