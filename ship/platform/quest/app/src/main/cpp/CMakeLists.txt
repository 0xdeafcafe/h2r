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

add_library(h2quest SHARED
    main.c
    xr.c
    gl.c
    xrmath.c
    codec.c
    limits.c
    record.c
    pose.c
    eyes_feedback.c
    stream.c
    audio.c
    audio_buf.c
    app_link.c
    ui.c
    ui_draw.c
    ui_text.c
)

target_include_directories(h2quest PRIVATE "${OPENXR_SDK}/include"
                                           "${OPENXR_SDK}/src/common")

target_link_libraries(h2quest
    openxr_loader
    EGL
    GLESv3
    android
    mediandk
    aaudio
    log
)

target_compile_options(h2quest PRIVATE -Wall -Wextra -O2)
