# Only built when app/libs/discord_partner_sdk.aar is present (see app/build.gradle.kts).
cmake_minimum_required(VERSION 3.22.1)
project(wulfify_discord CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(discord_partner_sdk REQUIRED CONFIG)

add_library(wulfify_discord SHARED discord_jni.cpp)
target_link_libraries(wulfify_discord discord_partner_sdk::discord_partner_sdk log)
