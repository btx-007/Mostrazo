# libjpeg-turbo is built with MSVC plus the NASM assembler. Some CMake versions take NASM for a
# Microsoft compiler and then refuse to generate because they know no C runtime or debug format
# option for it. NASM needs none of them, so declare them all as empty.
foreach(rt MultiThreaded MultiThreadedDLL MultiThreadedDebug MultiThreadedDebugDLL)
  set(CMAKE_ASM_NASM_COMPILE_OPTIONS_MSVC_RUNTIME_LIBRARY_${rt} "")
endforeach()
foreach(fmt Embedded ProgramDatabase EditAndContinue)
  set(CMAKE_ASM_NASM_COMPILE_OPTIONS_MSVC_DEBUG_INFORMATION_FORMAT_${fmt} "")
endforeach()
