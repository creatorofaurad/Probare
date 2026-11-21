cmake_minimum_required(VERSION 3.16)
project(probare_mutator LANGUAGES C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)

find_package(Threads REQUIRED)

add_library(probare_mutator SHARED probare_mutator.c)
target_compile_options(probare_mutator PRIVATE -O2 -Wall -Wextra -Werror -fPIC)
target_link_libraries(probare_mutator PRIVATE Threads::Threads)
set_target_properties(probare_mutator PROPERTIES PREFIX "lib" OUTPUT_NAME "probare_mutator")
