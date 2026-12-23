# /bin/bash --noprofile --norc -p omite también BASH_ENV y funciones heredadas.
# Solo builtins. La ruta entra literalmente como $1.
[[ -d "$1" && -x "$1" ]] || { printf 'Carpeta WSL inaccesible\n' >&2; exit 1; }
files= wrapper= jdk= sdk=
for name in settings.gradle settings.gradle.kts build.gradle build.gradle.kts; do
    if [[ -f "$1/$name" ]]; then files="${files}${files:+, }$name"; fi
done
if [[ -f "$1/gradlew" && -x "$1/gradlew" ]]; then wrapper=./gradlew; fi
for p in "$JAVA_HOME" /usr/lib/jvm/default-java /usr; do
    if [[ "$p" == /* && -f "$p/bin/java" && -x "$p/bin/java" && -f "$p/bin/javac" && -x "$p/bin/javac" ]]; then
        jdk=$p
        break
    fi
done
for p in "$ANDROID_HOME" "$ANDROID_SDK_ROOT" "$HOME/Android/Sdk"; do
    if [[ "$p" == /* && -d "$p/platforms" && -d "$p/build-tools" ]]; then
        sdk=$p
        break
    fi
done
printf '%s\0' "$files" "$wrapper" "$jdk" "$sdk"
