#!/usr/bin/env bash
set -euo pipefail

log="$RUNNER_TEMP/gradle.log"
if ./gradlew --no-daemon "$@" 2>&1 | tee "$log"; then
    exit 0
fi

if grep -q 'There were failing tests' "$log" ||
    ! grep -Eq 'could not resolve plugin artifact|Could not (GET|HEAD|download) ' "$log"; then
    exit 1
fi

echo "::warning::Gradle could not fetch a dependency. Retrying once in 15 seconds."
sleep 15
exec ./gradlew --no-daemon "$@"
