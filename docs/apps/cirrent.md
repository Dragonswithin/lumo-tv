# Cirrent Wi-Fi provisioning

The M60-D1 firmware includes a third-party Wi-Fi provisioning suite.
The package identifies Cirrent agent 2.0.5 and WCM 2.0.4. The agent,
its command-line client and its library work with a platform adapter
that reads connection and model settings.

## What the files establish

The startup script checks whether the feature is enabled and can
remain idle when it is off. The package describes temporary access
point setup, discovery, connection checks and network diagnostics.
It also defines telemetry for provisioning and connection events.
Strings describing a feature cannot tell us whether it was active
or whether a particular device sent data.

## Why it stayed unchanged

The software can be involved in initial setup and reconnection.
An idle sample cannot establish that it is safe to remove. The two
[December 20 changes](../reproduce.md) preserve Wi-Fi setup,
discovery and the existing radio configuration. Exclude private
provisioning material and network settings from any shared report.
