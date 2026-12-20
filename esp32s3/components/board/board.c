// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

// The Waveshare ESP32-S3-AMOLED-1.91: a 240x536 AMOLED with an RM67162
// controller on QSPI, driven with Espressif's SH8601 driver as Waveshare's own
// examples do, and the LiPo cell's voltage on an ADC pin. Pins and the panel's
// initialisation are those of Waveshare's ESP-IDF example (LVGL_Test_90).

#include "board.h"

#include <string.h>
#include "driver/gpio.h"
#include "driver/rtc_io.h"
#include "driver/spi_master.h"
#include "esp_adc/adc_cali.h"
#include "esp_adc/adc_cali_scheme.h"
#include "esp_adc/adc_oneshot.h"
#include "esp_check.h"
#include "esp_heap_caps.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_lcd_sh8601.h"
#include "esp_sleep.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"

static const char *TAG = "board";

#define LCD_HOST SPI2_HOST
#define PIN_LCD_CS 6
#define PIN_LCD_PCLK 47
#define PIN_LCD_DATA0 18
#define PIN_LCD_DATA1 7
#define PIN_LCD_DATA2 48
#define PIN_LCD_DATA3 5
#define PIN_LCD_RST 17

// The BOOT button pulls GPIO0 to ground. (The other button, RST, resets the
// chip and cannot be read.)
#define PIN_BUTTON GPIO_NUM_0

// Pixels go out in pieces of this many lines, from a buffer the SPI driver can
// use for DMA (the images themselves are in PSRAM, which it cannot).
#define CHUNK_LINES 32

// The cell is on ADC1 channel 0 (GPIO1) through a divider that halves it.
#define BATTERY_ADC_CHANNEL ADC_CHANNEL_0
#define BATTERY_DIVIDER 2

static const sh8601_lcd_init_cmd_t lcd_init_cmds[] = {
    {0x11, (uint8_t []){0x00}, 0, 120},                     // sleep out
    {0x3A, (uint8_t []){0x55}, 1, 0},                       // 16 bits per pixel
    {0x2A, (uint8_t []){0x00, 0x00, 0x02, 0x17}, 4, 0},
    {0x2B, (uint8_t []){0x00, 0x00, 0x00, 0xEF}, 4, 0},
    {0x51, (uint8_t []){0x00}, 1, 10},                      // brightness 0
    {0x29, (uint8_t []){0x00}, 0, 10},                      // display on
    {0x51, (uint8_t []){0xFF}, 1, 0},                       // brightness full
};

static esp_lcd_panel_handle_t s_panel;
static SemaphoreHandle_t s_sent;
static uint16_t *s_chunk;

static adc_oneshot_unit_handle_t s_adc;
static adc_cali_handle_t s_adc_cali;

static bool on_sent(esp_lcd_panel_io_handle_t io, esp_lcd_panel_io_event_data_t *data, void *ctx)
{
    BaseType_t woken = pdFALSE;
    xSemaphoreGiveFromISR(s_sent, &woken);
    return woken == pdTRUE;
}

// Send the `lines` lines of `width` pixels in s_chunk to (x, y) of the panel.
static esp_err_t send_chunk(int x, int y, int width, int lines)
{
    ESP_RETURN_ON_ERROR(esp_lcd_panel_draw_bitmap(s_panel, x, y, x + width, y + lines, s_chunk),
                        TAG, "draw");
    xSemaphoreTake(s_sent, portMAX_DELAY);
    return ESP_OK;
}

esp_err_t amoled_init(void)
{
    s_sent = xSemaphoreCreateBinary();
    s_chunk = heap_caps_malloc(AMOLED_WIDTH * CHUNK_LINES * sizeof(uint16_t), MALLOC_CAP_DMA);
    ESP_RETURN_ON_FALSE(s_sent && s_chunk, ESP_ERR_NO_MEM, TAG, "transfer buffer");

    const spi_bus_config_t bus = SH8601_PANEL_BUS_QSPI_CONFIG(
        PIN_LCD_PCLK, PIN_LCD_DATA0, PIN_LCD_DATA1, PIN_LCD_DATA2, PIN_LCD_DATA3,
        AMOLED_WIDTH * CHUNK_LINES * sizeof(uint16_t));
    ESP_RETURN_ON_ERROR(spi_bus_initialize(LCD_HOST, &bus, SPI_DMA_CH_AUTO), TAG, "SPI bus");

    esp_lcd_panel_io_handle_t io = NULL;
    const esp_lcd_panel_io_spi_config_t io_config = SH8601_PANEL_IO_QSPI_CONFIG(PIN_LCD_CS, on_sent, NULL);
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_spi((esp_lcd_spi_bus_handle_t)LCD_HOST, &io_config, &io),
                        TAG, "panel IO");

    sh8601_vendor_config_t vendor = {
        .init_cmds = lcd_init_cmds,
        .init_cmds_size = sizeof(lcd_init_cmds) / sizeof(lcd_init_cmds[0]),
        .flags = {
            .use_qspi_interface = 1,
        },
    };
    const esp_lcd_panel_dev_config_t panel_config = {
        .reset_gpio_num = PIN_LCD_RST,
        .rgb_ele_order = LCD_RGB_ELEMENT_ORDER_RGB,
        .bits_per_pixel = 16,
        .vendor_config = &vendor,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_sh8601(io, &panel_config, &s_panel), TAG, "panel");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_reset(s_panel), TAG, "panel reset");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_init(s_panel), TAG, "panel init");

    // The panel's memory holds anything after power-up.
    memset(s_chunk, 0, AMOLED_WIDTH * CHUNK_LINES * sizeof(uint16_t));
    for (int y = 0; y < AMOLED_HEIGHT; y += CHUNK_LINES) {
        int lines = AMOLED_HEIGHT - y < CHUNK_LINES ? AMOLED_HEIGHT - y : CHUNK_LINES;
        ESP_RETURN_ON_ERROR(send_chunk(0, y, AMOLED_WIDTH, lines), TAG, "clear");
    }
    ESP_RETURN_ON_ERROR(esp_lcd_panel_disp_on_off(s_panel, true), TAG, "panel on");

    const gpio_config_t button = {
        .pin_bit_mask = 1ULL << PIN_BUTTON,
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
    };
    ESP_RETURN_ON_ERROR(gpio_config(&button), TAG, "button");

    // The battery's ADC channel, calibrated if the chip has the data for it.
    const adc_oneshot_unit_init_cfg_t unit = { .unit_id = ADC_UNIT_1 };
    ESP_RETURN_ON_ERROR(adc_oneshot_new_unit(&unit, &s_adc), TAG, "ADC");
    const adc_oneshot_chan_cfg_t channel = { .bitwidth = ADC_BITWIDTH_DEFAULT, .atten = ADC_ATTEN_DB_12 };
    ESP_RETURN_ON_ERROR(adc_oneshot_config_channel(s_adc, BATTERY_ADC_CHANNEL, &channel), TAG, "ADC channel");
    const adc_cali_curve_fitting_config_t cali = {
        .unit_id = ADC_UNIT_1,
        .chan = BATTERY_ADC_CHANNEL,
        .atten = ADC_ATTEN_DB_12,
        .bitwidth = ADC_BITWIDTH_DEFAULT,
    };
    if (adc_cali_create_scheme_curve_fitting(&cali, &s_adc_cali) != ESP_OK) {
        s_adc_cali = NULL;
    }
    return ESP_OK;
}

esp_err_t amoled_draw(const uint16_t *image, int image_width, int x, int y, int w, int h)
{
    // Where the image lies on the panel. The panel only takes areas that
    // start and end on even coordinates, so the offset is even and the part is
    // widened to even bounds; what that adds outside the image is black.
    const int offset = ((AMOLED_WIDTH - image_width) / 2 + 1) & ~1;
    int x0 = (offset + x) & ~1;
    int x1 = (offset + x + w + 1) & ~1;
    int y0 = y & ~1;
    int y1 = (y + h + 1) & ~1;
    if (x0 < 0) x0 = 0;
    if (x1 > AMOLED_WIDTH) x1 = AMOLED_WIDTH;
    if (y1 > AMOLED_HEIGHT) y1 = AMOLED_HEIGHT;
    if (x0 >= x1 || y0 >= y1) {
        return ESP_OK;
    }
    const int width = x1 - x0;

    for (int line = y0; line < y1; line += CHUNK_LINES) {
        const int lines = y1 - line < CHUNK_LINES ? y1 - line : CHUNK_LINES;
        uint16_t *to = s_chunk;
        for (int l = line; l < line + lines; l++) {
            const uint16_t *from = image + (size_t)l * image_width;
            for (int px = x0; px < x1; px++) {
                const int ix = px - offset;
                *to++ = (ix >= 0 && ix < image_width) ? from[ix] : 0;
            }
        }
        ESP_RETURN_ON_ERROR(send_chunk(x0, line, width, lines), TAG, "draw");
    }
    return ESP_OK;
}

int battery_millivolts(void)
{
    int raw = 0;
    if (!s_adc || adc_oneshot_read(s_adc, BATTERY_ADC_CHANNEL, &raw) != ESP_OK) {
        return -1;
    }
    int millivolts = raw * 3300 / 4096;
    if (s_adc_cali) {
        adc_cali_raw_to_voltage(s_adc_cali, raw, &millivolts);
    }
    return millivolts * BATTERY_DIVIDER;
}

bool button_pressed(void)
{
    return gpio_get_level(PIN_BUTTON) == 0;
}

void power_off(void)
{
    // An AMOLED that shows nothing draws next to nothing.
    esp_lcd_panel_disp_on_off(s_panel, false);

    // Let go of the button first, or it would wake the chip at once.
    while (button_pressed()) {
        vTaskDelay(pdMS_TO_TICKS(10));
    }
    vTaskDelay(pdMS_TO_TICKS(50));

    // The button's pin stays pulled up in deep sleep, and wakes the chip when
    // it goes low.
    rtc_gpio_pullup_en(PIN_BUTTON);
    rtc_gpio_pulldown_dis(PIN_BUTTON);
    esp_sleep_enable_ext0_wakeup(PIN_BUTTON, 0);
    esp_deep_sleep_start();
}
