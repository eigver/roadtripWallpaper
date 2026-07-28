
#make whis ucrt
#user@name UCRT64 /c/Users/eigver/Documents/GitHub/wallpaper_random
#command: cmake --build build


cmake_minimum_required(VERSION 3.20)

project(wallpaper_random)

set(CMAKE_CXX_STANDARD 20)

set(SFML_STATIC_LIBRARIES ON)

find_package(SFML 3.1 REQUIRED COMPONENTS Graphics)

add_executable(wallpaper_random
    engine/main.cpp
)

target_link_libraries(wallpaper_random PRIVATE
    SFML::Graphics
)

target_link_options(wallpaper_random PRIVATE
    -static
    -static-libstdc++
    -static-libgcc
)
target_compile_options(wallpaper_random PRIVATE
    $<$<CONFIG:Release>:-O2>
)