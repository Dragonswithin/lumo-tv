#!/bin/sh
# The TV starts this service at app mount even when remote logging is off.
# Return it to the stopped state so init does not respawn it.
exec /bin/stop S3LoggingClient
