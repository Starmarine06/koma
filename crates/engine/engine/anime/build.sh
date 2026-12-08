#!/bin/bash
# Rebuilds engine/koma-anime.jar (Aniyomi source API + stubs + Koma's host).
# Usage: build.sh <path to Suwayomi-Server jar>     Needs a JDK and the Kotlin compiler bundled with IntelliJ IDEA (see build-kotlin.sh).
set -e
cd "$(dirname "$0")"
J="$1"; rm -rf build; mkdir -p build/classes
javac -d build/classes stubs/fi/NanoHTTPD.java
./build-kotlin.sh "$J;build/classes" build/classes $(find aniyomi stubs host -name "*.kt")
(cd build/classes && jar cf ../koma-anime.jar .)
cp build/koma-anime.jar ../koma-anime.jar
