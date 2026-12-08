# Verifies ARM64 instruction boundaries at build time:
# - Baseline libraries (EXPECT_SDOT=OFF) and BASELINE_DIR object files must emit zero ARMv8.2 dot-product (sdot/udot) or
#   ARMv8.6 i8mm (smmla/ummla/usmmla) instructions so ARMv8.0 Android 12+ devices never hit SIGILL.
# - ARMv8.2 / dispatched libraries (EXPECT_SDOT=ON) must emit sdot instructions, emit zero i8mm instructions (which disable
#   tinyBLAS in ggml-cpu.c), and retain llamafile_sgemm when EXPECT_LLAMAFILE=ON.
execute_process(COMMAND "${OBJDUMP}" -d --no-show-raw-insn "${LIB}" OUTPUT_VARIABLE disasm COMMAND_ERROR_IS_FATAL ANY)
if(disasm MATCHES "\t(smmla|ummla|usmmla)\t")
    message(FATAL_ERROR "${LIB} contains ARMv8.6 i8mm instructions (disables tinyBLAS and breaks ARMv8.2 targets)")
endif()
if(EXPECT_SDOT)
    if(NOT disasm MATCHES "\tsdot\t")
        message(FATAL_ERROR "${LIB} contains no ARMv8.2 sdot instructions")
    endif()
else()
    if(disasm MATCHES "\t(sdot|udot)\t")
        message(FATAL_ERROR "${LIB} contains ARMv8.2 dot-product instructions in baseline armv8-a build")
    endif()
endif()
if(EXPECT_LLAMAFILE)
    execute_process(COMMAND "${NM}" "${LIB}" OUTPUT_VARIABLE syms COMMAND_ERROR_IS_FATAL ANY)
    if(NOT syms MATCHES "llamafile_sgemm")
        message(FATAL_ERROR "${LIB} is missing tinyBLAS (llamafile_sgemm)")
    endif()
endif()
if(DEFINED BASELINE_DIR)
    foreach(obj frontend.c.o model.c.o dispatch.c.o threads.c.o kernels.c.o)
        execute_process(COMMAND "${OBJDUMP}" -d --no-show-raw-insn "${BASELINE_DIR}/${obj}"
            OUTPUT_VARIABLE obj_disasm COMMAND_ERROR_IS_FATAL ANY)
        if(obj_disasm MATCHES "\t(sdot|udot|smmla|ummla|usmmla)\t")
            message(FATAL_ERROR "${BASELINE_DIR}/${obj} contains ARMv8.2/v8.6 instructions in baseline armv8-a TU")
        endif()
    endforeach()
endif()