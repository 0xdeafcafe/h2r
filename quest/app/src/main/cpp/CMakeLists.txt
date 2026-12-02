# The Quest player app: OpenXR + MediaCodec, one native activity.
#
# The OpenXR loader builds from the vendored Khronos SDK source
# (third_party/openxr, see the README) - on Android the loader finds the
# runtime's binder service, so no per-vendor SDK is needed.
cmake_minimum_required(VERSION 3.22.1)
project(h2quest LANGUAGES C)

set(OPENXR_SDK "${CMAKE_CURRENT_SOURCE_DIR}/../../../../third_party/openxr"
    CACHE PATH "OpenXR SDK source (loader)")

add_subdirectory("${OPENXR_SDK}/src/loader" openxr-loader EXCLUDE_FROM_ALL)

add_library(h2quest SHARED
    main.c
    xr.c
    gl.c
    codec.c
    stream.c
)

target_link_libraries(h2quest
    openxr_loader
    EGL
    GLESv3
    android
    mediandk
    log
)

target_compile_options(h2quest PRIVATE -Wall -Wextra -O2)
