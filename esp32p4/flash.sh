#!/bin/sh
# Build, flash and (with -m) watch the console. PORT defaults to /dev/ttyACM0.
# The bootloader must be the one this build produced: it carries the chip
# revision and flash settings of sdkconfig.defaults.
set -e
cd "$(dirname "$0")"
cargo build --release
out=target/riscv32imafc-esp-espidf/release
bootloader=$(ls -t "$out"/build/esp-idf-sys-*/out/build/bootloader/bootloader.bin | head -1)
monitor=
[ "$1" = "-m" ] && monitor=--monitor
exec espflash flash --port "${PORT:-/dev/ttyACM0}" --chip esp32p4 --flash-size 16mb \
    --partition-table partitions.csv --bootloader "$bootloader" $monitor \
    "$out/agl-slint-cluster-esp32p4"
