#!/usr/bin/env bash
set -euo pipefail

# A dependency a repository failed to serve is retried, twice, later each
# time. Gradle keeps a module it found in no repository as missing, so a
# retry asks the repositories again rather than reading that back.
log="$RUNNER_TEMP/gradle.log"

# What each repository answers this runner for what Gradle could not
# fetch, which Gradle does not say of a plugin.
probe() {
    local urls coords group artifact version path repo url
    urls=$(grep -oE "Could not (GET|HEAD) '[^']+'" "$log" | cut -d"'" -f2 || true)
    for coords in $(grep -oE "could not resolve plugin artifact '[^']+'" "$log" | cut -d"'" -f2 || true); do
        IFS=: read -r group artifact version <<<"$coords"
        path="${group//.//}/$artifact/$version/$artifact-$version.pom"
        for repo in https://dl.google.com/dl/android/maven2 https://repo.maven.apache.org/maven2 https://plugins.gradle.org/m2; do
            urls+=$'\n'"$repo/$path"
        done
    done
    for url in $(sort -u <<<"$urls"); do
        curl -sSL -o /dev/null --max-time 30 -w "%{http_code} $url\n" "$url" || true
    done
}

refresh=()
for wait in 30 90 0; do
    if ./gradlew --no-daemon "${refresh[@]}" "$@" 2>&1 | tee "$log"; then
        exit 0
    fi
    if grep -q 'There were failing tests' "$log" ||
        ! grep -Eq 'could not resolve plugin artifact|Could not (GET|HEAD|download) ' "$log"; then
        exit 1
    fi
    probe
    if [[ $wait == 0 ]]; then
        exit 1
    fi
    echo "::warning::Gradle could not fetch a dependency. Retrying in $wait seconds."
    sleep "$wait"
    refresh=(--refresh-dependencies)
done
