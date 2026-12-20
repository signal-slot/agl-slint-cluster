#!/bin/sh
# Runs the check for the machine it is on: `./run.sh`, or `BOARD=s3 ./run.sh`
# for the other board's screen. The target is named because this
# directory inherits ../.cargo/config.toml, which builds for the ESP32-P4.
set -e
cd "$(dirname "$0")"
exec cargo run --target "$(rustc -vV | sed -n 's/^host: //p')" -- "$@"
