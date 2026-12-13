#!/usr/bin/env bash
set -euo pipefail

# A dependency a repository failed to serve is retried, twice, later each
# time. Gradle keeps a module it found in no repository as missing, so a
# retry asks the repositories again rather than reading that back.
log="$RUNNER_TEMP/gradle.log"
refresh=()
for wait in 30 90 0; do
    if ./gradlew --no-daemon "${refresh[@]}" "$@" 2>&1 | tee "$log"; then
        exit 0
    fi
    if [[ $wait == 0 ]] || grep -q 'There were failing tests' "$log" ||
        ! grep -Eq 'could not resolve plugin artifact|Could not (GET|HEAD|download) ' "$log"; then
        exit 1
    fi
    echo "::warning::Gradle could not fetch a dependency. Retrying in $wait seconds."
    sleep "$wait"
    refresh=(--refresh-dependencies)
done
