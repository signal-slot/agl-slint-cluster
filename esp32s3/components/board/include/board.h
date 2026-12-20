// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

// The AMOLED panel as it is wired: upright it is 240 pixels wide and 536 high.
#define AMOLED_WIDTH 240
#define AMOLED_HEIGHT 536
// A pixel is 16 bits, RGB565 with the high byte first.

// Bring up the panel and clear it to black.
esp_err_t amoled_init(void);

// Send part of an image to the panel. The image is `image_width` pixels wide
// and AMOLED_HEIGHT high, and is shown centred between the panel's long edges
// (it is narrower than the panel; the rest stays black). (x, y, w, h) is the
// part of it to send, in its own pixels. Returns when it has been sent.
esp_err_t amoled_draw(const uint16_t *image, int image_width, int x, int y, int w, int h);

// The LiPo cell's voltage in millivolts, or a negative number if it cannot be
// read. With no battery connected this is whatever the charger puts out.
int battery_millivolts(void);

// Whether the BOOT button (the one that is not RST) is held down.
bool button_pressed(void);

// "Off": blank the panel and put the chip into deep sleep until the BOOT
// button is pressed again. Waits for the button to be let go of first. Does
// not return; waking up is a restart.
void power_off(void);

#ifdef __cplusplus
}
#endif
