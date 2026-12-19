cmake_minimum_required(VERSION 3.22)
project(hexspeech LANGUAGES C CXX)

include(FetchContent)
include(ExternalProject)
set(BUILD_SHARED_LIBS OFF CACHE BOOL "Link Whisper and ggml into the JNI library" FORCE)
set(WHISPER_BUILD_TESTS OFF CACHE BOOL "")
set(WHISPER_BUILD_EXAMPLES OFF CACHE BOOL "")
set(WHISPER_BUILD_SERVER OFF CACHE BOOL "")
set(GGML_NATIVE OFF CACHE BOOL "")
set(GGML_OPENMP OFF CACHE BOOL "")
set(GGML_LLAMAFILE OFF CACHE BOOL "")
set(GGML_CPU_ARM_ARCH armv8-a CACHE STRING "")
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
# Interactive decoding needs optimized kernels even in the debuggable APK.
add_compile_options($<$<CONFIG:Debug>:-O2>)
# Only the JNI entry points (JNIEXPORT) are exported; unused code, such as ggml's backend loader, is dropped.
set(CMAKE_C_VISIBILITY_PRESET hidden)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_VISIBILITY_INLINES_HIDDEN ON)
add_compile_options(-fvisibility=hidden -ffunction-sections -fdata-sections)
# A keyboard's process should not carry code that forks, executes programs, sets a ptracer or loads shared objects from
# a path: the patch keeps ggml_abort's backtrace in process (stock ggml forks gdb or lldb). A bump it no longer fits fails.
# whisper-state-timings.patch reads a decode's encoder and decoder time from its own state, and whisper-threadpool.patch
# lets a decode's state run on a thread pool kept with the model, which dictation keeps and Labs › Diagnostics compares.
# whisper-language-choice.patch lets Labs › Automatic listens for the language pick a decode's language among a few, from
# the first window the decode encodes anyway.
find_program(PATCH_EXECUTABLE patch REQUIRED)
FetchContent_Declare(whisper_cpp
    URL https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/d1be6fde11ac6e0407606b4e42fe72d34add8037
    URL_HASH SHA256=645445da884df6dbd52b30f82d7be7c01d1767c938714e477e786b88d529e9f4
    TLS_VERIFY ON
    PATCH_COMMAND ${PATCH_EXECUTABLE} -p1 -N -t -F0 -i ${CMAKE_CURRENT_LIST_DIR}/ggml-no-debugger.patch
          COMMAND ${PATCH_EXECUTABLE} -p1 -N -t -F0 -i ${CMAKE_CURRENT_LIST_DIR}/whisper-state-timings.patch
          COMMAND ${PATCH_EXECUTABLE} -p1 -N -t -F0 -i ${CMAKE_CURRENT_LIST_DIR}/whisper-threadpool.patch
          COMMAND ${PATCH_EXECUTABLE} -p1 -N -t -F0 -i ${CMAKE_CURRENT_LIST_DIR}/whisper-language-choice.patch)
FetchContent_MakeAvailable(whisper_cpp)
# The second copy below builds Whisper and ggml again through this file, stopping here.
if(HEX_SPEECH_DEPS_ONLY)
    return()
endif()

function(hexspeech_library name)
    add_library(${name} SHARED hexspeech.cpp)
    target_compile_features(${name} PRIVATE cxx_std_17)
    target_compile_options(${name} PRIVATE -march=armv8-a)
    target_link_libraries(${name} PRIVATE ${ARGN} android log)
    target_link_options(${name} PRIVATE -Wl,--gc-sections -Wl,--exclude-libs,ALL)
    add_custom_command(TARGET ${name} POST_BUILD VERBATIM
        COMMAND ${CMAKE_COMMAND} -DNM=${CMAKE_NM} -DLIB=$<TARGET_FILE:${name}> -P ${CMAKE_CURRENT_LIST_DIR}/check-imports.cmake)
endfunction()

# Baseline ARMv8.0 build: runs on any arm64 processor (zero sdot / FP16 instructions).
hexspeech_library(hexspeech whisper)
add_custom_command(TARGET hexspeech POST_BUILD VERBATIM
    COMMAND ${CMAKE_COMMAND} -DOBJDUMP=${CMAKE_OBJDUMP} -DNM=${CMAKE_NM} -DLIB=$<TARGET_FILE:hexspeech>
        -DEXPECT_SDOT=OFF -DEXPECT_LLAMAFILE=OFF -P ${CMAKE_CURRENT_LIST_DIR}/check-isa.cmake)

# libhexspeech_v82: the same library with ggml's CPU code built for ARMv8.2 with dot-product and FP16 arithmetic plus
# tinyBLAS (GGML_LLAMAFILE=ON). Do NOT add +i8mm: ggml-cpu.c undefines GGML_USE_LLAMAFILE when __ARM_FEATURE_MATMUL_INT8
# is enabled. Whisper.kt and JNI_OnLoad require every AT_HWCAP bit this -march flag enables before loading it.
set(HEX_SPEECH_V82_ARCH armv8.2-a+dotprod+fp16 CACHE STRING "GGML_CPU_ARM_ARCH of libhexspeech_v82")
set(v82 ${CMAKE_CURRENT_BINARY_DIR}/v82)
set(v82_archives ${v82}/libwhisper.a ${v82}/libggml.a ${v82}/libggml-cpu.a ${v82}/libggml-base.a)
set(v82_args -DHEX_SPEECH_DEPS_ONLY=ON -DGGML_CPU_ARM_ARCH=${HEX_SPEECH_V82_ARCH} -DGGML_LLAMAFILE=ON
    -DFETCHCONTENT_SOURCE_DIR_WHISPER_CPP=${whisper_cpp_SOURCE_DIR} -DCMAKE_ARCHIVE_OUTPUT_DIRECTORY=${v82})
foreach(var CMAKE_TOOLCHAIN_FILE CMAKE_BUILD_TYPE CMAKE_MAKE_PROGRAM ANDROID_ABI ANDROID_PLATFORM ANDROID_NDK ANDROID_STL
        ANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES ANDROID_USE_LEGACY_TOOLCHAIN_FILE)
    if(DEFINED ${var})
        list(APPEND v82_args -D${var}=${${var}})
    endif()
endforeach()
ExternalProject_Add(hexspeech_v82_deps
    SOURCE_DIR ${CMAKE_CURRENT_LIST_DIR}
    BINARY_DIR ${v82}/build
    CMAKE_ARGS ${v82_args}
    BUILD_COMMAND ${CMAKE_COMMAND} --build <BINARY_DIR> --target whisper
    BUILD_ALWAYS ON
    INSTALL_COMMAND ""
    BUILD_BYPRODUCTS ${v82_archives})
hexspeech_library(hexspeech_v82 -Wl,--start-group ${v82_archives} -Wl,--end-group)
target_compile_definitions(hexspeech_v82 PRIVATE HEX_SPEECH_V82=1)
target_include_directories(hexspeech_v82 PRIVATE ${whisper_cpp_SOURCE_DIR}/include ${whisper_cpp_SOURCE_DIR}/ggml/include)
add_dependencies(hexspeech_v82 hexspeech_v82_deps)
add_custom_command(TARGET hexspeech_v82 POST_BUILD VERBATIM
    COMMAND ${CMAKE_COMMAND} -DOBJDUMP=${CMAKE_OBJDUMP} -DNM=${CMAKE_NM} -DLIB=$<TARGET_FILE:hexspeech_v82>
        -DEXPECT_SDOT=ON -DEXPECT_LLAMAFILE=ON
        -DBASELINE_OBJ=${CMAKE_CURRENT_BINARY_DIR}/CMakeFiles/hexspeech_v82.dir/hexspeech.cpp.o
        -P ${CMAKE_CURRENT_LIST_DIR}/check-isa.cmake)

# Faster English dictation (Labs): NVIDIA's Parakeet TDT-CTC 110M through vendored tstt (MIT, C99, zero external
# dependencies), in libhexenglish.so, loaded only when that switch is on. One arm64 binary carries ARMv8.0 NEON,
# ARMv8.2 dot-product (sdot) and ARMv8.2 FP16 kernel tables and picks one at load from AT_HWCAP.
add_library(tstt OBJECT
    tstt/frontend.c
    tstt/model.c
    tstt/dispatch.c
    tstt/threads.c
    tstt/kernels.c
    tstt/kernels_arm64_sdot.c
    tstt/kernels_arm64_fp16.c)
target_compile_features(tstt PRIVATE c_std_99)
target_compile_options(tstt PRIVATE -O3 -Wall -Wextra -Wno-unused-function)
target_compile_definitions(tstt PRIVATE TSTT_DISPATCH_ARM64)
set_source_files_properties(
    tstt/frontend.c tstt/model.c tstt/dispatch.c tstt/threads.c
    PROPERTIES COMPILE_OPTIONS "-march=armv8-a")
set_source_files_properties(tstt/kernels.c PROPERTIES
    COMPILE_OPTIONS "-march=armv8-a;-DTSTT_NO_DOTPROD;-DTSTT_EMIT_ARM64_TABLES;-DTSTT_KNAME=tstt_kernels_neon")
set_source_files_properties(tstt/kernels_arm64_sdot.c PROPERTIES
    COMPILE_OPTIONS "-march=armv8.2-a+dotprod")
set_source_files_properties(tstt/kernels_arm64_fp16.c PROPERTIES
    COMPILE_OPTIONS "-march=armv8.2-a+dotprod+fp16")

add_library(hexenglish SHARED hexenglish.cpp $<TARGET_OBJECTS:tstt>)
target_compile_features(hexenglish PRIVATE cxx_std_17)
target_compile_options(hexenglish PRIVATE -O3 -fno-exceptions -fno-rtti -march=armv8-a)
target_include_directories(hexenglish PRIVATE ${CMAKE_CURRENT_LIST_DIR}/tstt)
target_link_libraries(hexenglish PRIVATE $<$<CONFIG:Debug>:log> m)
target_link_options(hexenglish PRIVATE -Wl,--gc-sections -Wl,--exclude-libs,ALL)
add_custom_command(TARGET hexenglish POST_BUILD VERBATIM
    COMMAND ${CMAKE_COMMAND} -DNM=${CMAKE_NM} -DLIB=$<TARGET_FILE:hexenglish> -P ${CMAKE_CURRENT_LIST_DIR}/check-imports.cmake)
add_custom_command(TARGET hexenglish POST_BUILD VERBATIM
    COMMAND ${CMAKE_COMMAND} -DOBJDUMP=${CMAKE_OBJDUMP} -DNM=${CMAKE_NM} -DLIB=$<TARGET_FILE:hexenglish>
        -DEXPECT_SDOT=ON -DEXPECT_LLAMAFILE=OFF
        -DBASELINE_OBJ=${CMAKE_CURRENT_BINARY_DIR}/CMakeFiles/hexenglish.dir/hexenglish.cpp.o
        -DBASELINE_DIR=${CMAKE_CURRENT_BINARY_DIR}/CMakeFiles/tstt.dir/tstt
        -P ${CMAKE_CURRENT_LIST_DIR}/check-isa.cmake)
