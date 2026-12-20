idf_component_register(SRCS "board.c"
                       INCLUDE_DIRS "include"
                       PRIV_REQUIRES esp_lcd esp_lcd_sh8601 esp_driver_spi esp_driver_gpio esp_adc esp_hw_support)
