# The Quest player app: OpenXR + MediaCodec, one native activity.
#
# The OpenXR loader builds from the vendored Khronos SDK source
# (third_party/openxr, see the README) through its root build, which
# owns the generated headers the loader needs; on Android the loader
# finds the runtime's binder service, so no per-vendor SDK is needed.
cmake_minimum_required(VERSION 3.22.1)
project(h2quest LANGUAGES C)

set(OPENXR_SDK "${CMAKE_CURRENT_SOURCE_DIR}/../../../../third_party/openxr"
    CACHE PATH "OpenXR SDK source (loader)")

set(BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(BUILD_API_LAYERS OFF CACHE BOOL "" FORCE)
set(BUILD_CONFORMANCE_TESTS OFF CACHE BOOL "" FORCE)
set(BUILD_LOADER ON CACHE BOOL "" FORCE)
add_subdirectory("${OPENXR_SDK}" openxr EXCLUDE_FROM_ALL)

add_library(h2quest SHARED main.c xr.c gl.c xrmath.c pose.c ui_text.c)
if(H2QUEST_GAME)
    add_library(quest_host SHARED IMPORTED)
    set_target_properties(quest_host PROPERTIES IMPORTED_LOCATION "${H2QUEST_HOST}")
    target_compile_definitions(h2quest PRIVATE H2QUEST_GAME=1)
    target_sources(h2quest PRIVATE quest_game.c)
    target_link_libraries(h2quest quest_host)
else()
    target_sources(h2quest PRIVATE codec.c limits.c record.c eye_wire.c stream.c
                                  audio.c audio_buf.c app_link.c ui.c ui_draw.c)
    target_link_libraries(h2quest mediandk aaudio jnigraphics)

    # Both the manual APK and Gradle ship this library. Keep the four small
    # PNGs in it so neither packager needs a second copy of the UI artwork.
    set(art "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../../../content/ui/art")
    set(cursors "")
    foreach(variant human human-pressed covenant covenant-pressed)
        set(png "${art}/cursor-dot-${variant}.png")
        set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${png}")
        file(READ "${png}" data HEX)
        if(NOT data MATCHES "^89504e470d0a1a0a")
            message(FATAL_ERROR "Missing PNG data in ${png}. Check out the UI artwork with Git LFS.")
        endif()
        string(REGEX REPLACE "(..)" "0x\\1," bytes "${data}")
        string(REPLACE "-" "_" name "${variant}")
        string(APPEND cursors "static const unsigned char dot_${name}[] = {${bytes}};\n")
    endforeach()
    file(CONFIGURE OUTPUT cursor_png.h CONTENT "${cursors}" @ONLY)
    target_include_directories(h2quest PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
endif()

target_include_directories(h2quest PRIVATE "${OPENXR_SDK}/include"
                                           "${OPENXR_SDK}/src/common")

target_link_libraries(h2quest
    openxr_loader
    EGL
    GLESv3
    android
    log
)

target_compile_options(h2quest PRIVATE -Wall -Wextra -O2)
