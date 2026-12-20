idf_component_register(SRCS "esp_lcd_sh8601.c" INCLUDE_DIRS "include" PRIV_REQUIRES "driver" REQUIRES "esp_lcd")

# Upstream takes these from its idf_component.yml through the cmake_utilities
# component; given here, so that nothing has to be fetched.
target_compile_definitions(${COMPONENT_LIB} PRIVATE
    ESP_LCD_SH8601_VER_MAJOR=1 ESP_LCD_SH8601_VER_MINOR=0 ESP_LCD_SH8601_VER_PATCH=0)
