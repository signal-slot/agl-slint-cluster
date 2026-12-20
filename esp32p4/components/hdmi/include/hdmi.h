// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.
#pragma once

#include <stdint.h>
#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

#define HDMI_WIDTH 1280
#define HDMI_HEIGHT 720
// One pixel is three bytes in memory, in the order blue, green, red.
#define HDMI_BYTES_PER_PIXEL 3

// Bring up the ESP32-P4-PC's HDMI output (MIPI-DSI -> LT8912B) at 1280x720@60.
// Returns the two frame buffers the DSI host scans out from; both are cleared.
esp_err_t hdmi_init(uint8_t **fb0, uint8_t **fb1);

// Show `fb` (one of the two buffers from hdmi_init) from now on. Lines
// y0..y1 (exclusive) are the ones that changed since it was last shown.
esp_err_t hdmi_present(const uint8_t *fb, int y0, int y1);

#ifdef __cplusplus
}
#endif
