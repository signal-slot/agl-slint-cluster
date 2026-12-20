// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

// HDMI output of the Olimex ESP32-P4-PC: the ESP32-P4's MIPI-DSI host feeds a
// Lontium LT8912B bridge, configured over I2C. The wiring and the timing are
// the ones of Olimex's p4_board_demo (its ESP-BSP snapshot, HDMI 1280x720@60).

#include "hdmi.h"

#include <string.h>
#include "driver/i2c_master.h"
#include "esp_check.h"
#include "esp_lcd_lt8912b.h"
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_ldo_regulator.h"

static const char *TAG = "hdmi";

// LT8912B control bus. (The ES8311 audio codec shares these pins.)
#define HDMI_I2C_PORT 1
#define HDMI_I2C_SDA 7
#define HDMI_I2C_SCL 8
#define HDMI_I2C_HZ 400000

// LDO_VO3 powers the MIPI D-PHY.
#define DSI_PHY_LDO_CHAN 3
#define DSI_PHY_LDO_MV 2500
#define DSI_LANES 2
#define DSI_LANE_MBPS 1500

static esp_lcd_panel_handle_t s_panel;

esp_err_t hdmi_init(uint8_t **fb0, uint8_t **fb1)
{
    esp_ldo_channel_handle_t ldo = NULL;
    const esp_ldo_channel_config_t ldo_cfg = {
        .chan_id = DSI_PHY_LDO_CHAN,
        .voltage_mv = DSI_PHY_LDO_MV,
    };
    ESP_RETURN_ON_ERROR(esp_ldo_acquire_channel(&ldo_cfg, &ldo), TAG, "D-PHY power");

    esp_lcd_dsi_bus_handle_t dsi = NULL;
    const esp_lcd_dsi_bus_config_t bus_cfg = {
        .bus_id = 0,
        .num_data_lanes = DSI_LANES,
        .phy_clk_src = 0, // the driver's default
        .lane_bit_rate_mbps = DSI_LANE_MBPS,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_new_dsi_bus(&bus_cfg, &dsi), TAG, "DSI bus");

    i2c_master_bus_handle_t i2c = NULL;
    const i2c_master_bus_config_t i2c_cfg = {
        .clk_source = I2C_CLK_SRC_DEFAULT,
        .sda_io_num = HDMI_I2C_SDA,
        .scl_io_num = HDMI_I2C_SCL,
        .i2c_port = HDMI_I2C_PORT,
        .flags.enable_internal_pullup = true,
    };
    ESP_RETURN_ON_ERROR(i2c_new_master_bus(&i2c_cfg, &i2c), TAG, "I2C bus");

    // The bridge answers on three I2C addresses.
    esp_lcd_panel_lt8912b_io_t io = { 0 };
    const esp_lcd_panel_io_i2c_config_t io_main = LT8912B_IO_CFG(HDMI_I2C_HZ, LT8912B_IO_I2C_MAIN_ADDRESS);
    const esp_lcd_panel_io_i2c_config_t io_cec = LT8912B_IO_CFG(HDMI_I2C_HZ, LT8912B_IO_I2C_CEC_ADDRESS);
    const esp_lcd_panel_io_i2c_config_t io_avi = LT8912B_IO_CFG(HDMI_I2C_HZ, LT8912B_IO_I2C_AVI_ADDRESS);
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_i2c(i2c, &io_main, &io.main), TAG, "LT8912B main IO");
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_i2c(i2c, &io_cec, &io.cec_dsi), TAG, "LT8912B CEC IO");
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_i2c(i2c, &io_avi, &io.avi), TAG, "LT8912B AVI IO");

    // Two frame buffers, so a frame is drawn off screen and then swapped in.
    esp_lcd_dpi_panel_config_t dpi_cfg = LT8912B_1280x720_PANEL_60HZ_DPI_CONFIG_WITH_FBS(2);
    const esp_lcd_panel_lt8912b_video_timing_t timing = ESP_LCD_LT8912B_VIDEO_TIMING_1280x720_60Hz();
    lt8912b_vendor_config_t vendor_cfg = {
        .mipi_config = {
            .dsi_bus = dsi,
            .dpi_config = &dpi_cfg,
            .lane_num = DSI_LANES,
        },
    };
    memcpy(&vendor_cfg.video_timing, &timing, sizeof(timing));
    const esp_lcd_panel_dev_config_t panel_cfg = {
        .bits_per_pixel = 24,
        .rgb_ele_order = LCD_RGB_ELEMENT_ORDER_RGB,
        .reset_gpio_num = -1,
        .vendor_config = &vendor_cfg,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_lt8912b(&io, &panel_cfg, &s_panel), TAG, "LT8912B panel");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_reset(s_panel), TAG, "panel reset");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_init(s_panel), TAG, "panel init");

    void *a = NULL, *b = NULL;
    ESP_RETURN_ON_ERROR(esp_lcd_dpi_panel_get_frame_buffer(s_panel, 2, &a, &b), TAG, "frame buffers");
    memset(a, 0, HDMI_WIDTH * HDMI_HEIGHT * HDMI_BYTES_PER_PIXEL);
    memset(b, 0, HDMI_WIDTH * HDMI_HEIGHT * HDMI_BYTES_PER_PIXEL);
    *fb0 = a;
    *fb1 = b;
    return hdmi_present(a, 0, HDMI_HEIGHT);
}

esp_err_t hdmi_present(const uint8_t *fb, int y0, int y1)
{
    // Given one of its own frame buffers, the DPI panel copies nothing: it
    // writes the touched lines back from the cache and scans out from `fb`.
    return esp_lcd_panel_draw_bitmap(s_panel, 0, y0, HDMI_WIDTH, y1, fb);
}
