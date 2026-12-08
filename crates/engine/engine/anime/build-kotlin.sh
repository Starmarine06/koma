#!/bin/bash
# Usage: build-kotlin.sh <classpath> <out dir> <kotlin files...>   (uses the Kotlin compiler bundled with IntelliJ IDEA)
K="/c/Program Files/JetBrains/IntelliJ IDEA Community Edition 2025.1.3/plugins/Kotlin/kotlinc/lib"
CP="$1"; OUT="$2"; shift 2
java -Xmx1g -cp "$K/kotlin-preloader.jar" org.jetbrains.kotlin.preloading.Preloader -cp "$K/kotlin-compiler.jar" \
  org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect -cp "$CP" -d "$OUT" -jvm-target 17 \
  -Xskip-metadata-version-check -nowarn "$@"
