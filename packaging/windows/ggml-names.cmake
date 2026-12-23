# Names llama.cpp's ggml libraries libggml*.a, as other MinGW libraries are.
# On Windows it leaves out the "lib", and the build script of llama-cpp-sys-2
# then doesn't find them. CMake includes this file as the ggml project starts
# (CMAKE_PROJECT_ggml_INCLUDE) and runs it once its libraries are defined.
function(name_ggml_libraries)
  foreach(library ggml ggml-base ggml-cpu ggml-vulkan)
    if(TARGET ${library})
      set_target_properties(${library} PROPERTIES PREFIX lib)
    endif()
  endforeach()
endfunction()
cmake_language(DEFER CALL name_ggml_libraries)
