# Verifies ARM64 instruction boundaries at build time:
# - Baseline libraries (EXPECT_SDOT=OFF), BASELINE_OBJ and BASELINE_DIR object files must emit zero unguarded
#   ARMv8.1/v8.2/v8.6 instructions (LSE atomics, RDMA, FP16 arithmetic, dot-product, i8mm) so ARMv8.0 Android 12+
#   devices never hit SIGILL. Linked .so files may contain compiler-rt's runtime-gated -moutline-atomics helpers
#   (__aarch64_{cas,swp,ldadd,ldclr,ldeor,ldset}*), which check __aarch64_have_lse_atomics before using LSE.
# - ARMv8.2 / dispatched libraries (EXPECT_SDOT=ON) must emit sdot instructions, emit zero ARMv8.6 i8mm instructions
#   (which disable tinyBLAS in ggml-cpu.c and break ARMv8.2 targets), and retain llamafile_sgemm when EXPECT_LLAMAFILE=ON.
set(I8MM_RE "\t(smmla|ummla|usmmla|sudot|usdot)\t")
set(POST_V80_RE "\t(sdot|udot|smmla|ummla|usmmla|sudot|usdot|sqrdmlah|sqrdmlsh|swp[abhl]*|ld(add|clr|eor|set|smax|smin|umax|umin)[abhl]*|cas[abhlp]*)\t|\tf(mla|mls|add|sub|mul|div|max|min|maxnm|minnm|neg|abs|sqrt|recpe|recps|rsqrte|rsqrts|cmeq|cmge|cmgt|cmle|cmlt|abd)\t[^\n]*\\.[48]h|\tf(madd|msub|nmadd|nmsub|add|sub|mul|div|max|min|maxnm|minnm|neg|abs|sqrt|cmp|ccmp|csel)\t[ \t]*h[0-9]+,")

function(assert_baseline_clean target_path text allow_outline_atomics)
    if(allow_outline_atomics)
        string(REGEX REPLACE
            "[0-9a-f]+ <__aarch64_(cas|swp|ldadd|ldclr|ldeor|ldset)[0-9]+_(relax|acq|rel|acq_rel)>:\n([^\n]+\n)+"
            "" text "${text}")
    endif()
    if(text MATCHES "${POST_V80_RE}")
        message(FATAL_ERROR "${target_path} contains post-ARMv8.0 instructions in baseline armv8-a code: ${CMAKE_MATCH_0}")
    endif()
endfunction()

execute_process(COMMAND "${OBJDUMP}" -d --no-show-raw-insn "${LIB}" OUTPUT_VARIABLE disasm COMMAND_ERROR_IS_FATAL ANY)
if(disasm MATCHES "${I8MM_RE}")
    message(FATAL_ERROR "${LIB} contains ARMv8.6 i8mm instructions (disables tinyBLAS and breaks ARMv8.2 targets)")
endif()
if(EXPECT_SDOT)
    if(NOT disasm MATCHES "\tsdot\t")
        message(FATAL_ERROR "${LIB} contains no ARMv8.2 sdot instructions")
    endif()
else()
    assert_baseline_clean("${LIB}" "${disasm}" TRUE)
endif()
if(EXPECT_LLAMAFILE)
    execute_process(COMMAND "${NM}" "${LIB}" OUTPUT_VARIABLE syms COMMAND_ERROR_IS_FATAL ANY)
    if(NOT syms MATCHES "llamafile_sgemm")
        message(FATAL_ERROR "${LIB} is missing tinyBLAS (llamafile_sgemm)")
    endif()
endif()
if(DEFINED BASELINE_OBJ)
    execute_process(COMMAND "${OBJDUMP}" -d --no-show-raw-insn "${BASELINE_OBJ}"
        OUTPUT_VARIABLE obj_disasm COMMAND_ERROR_IS_FATAL ANY)
    assert_baseline_clean("${BASELINE_OBJ}" "${obj_disasm}" FALSE)
endif()
if(DEFINED BASELINE_DIR)
    foreach(obj frontend.c.o model.c.o dispatch.c.o threads.c.o kernels.c.o)
        execute_process(COMMAND "${OBJDUMP}" -d --no-show-raw-insn "${BASELINE_DIR}/${obj}"
            OUTPUT_VARIABLE obj_disasm COMMAND_ERROR_IS_FATAL ANY)
        assert_baseline_clean("${BASELINE_DIR}/${obj}" "${obj_disasm}" FALSE)
    endforeach()
endif()
