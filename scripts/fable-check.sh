#!/bin/bash
# Compile each example with the real Fable compiler (proves the sources are valid Fable/Feliz/Elmish input).
# usage: scripts/fable-check.sh [example ...]    (needs dotnet; installs Fable as a local tool from the NuGet cache/feed)
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
examples=("$@"); [ ${#examples[@]} -eq 0 ] && examples=(counter todo interop colorpicker subscriptions)
for ex in "${examples[@]}"; do
  tmp="$(mktemp -d)"; cp -r "$ROOT/examples/$ex/." "$tmp/"
  # the Elc.* packages come from this repository
  ( cd "$tmp" && . "$ROOT/packages/local-feed.sh" && dotnet new tool-manifest > /dev/null 2>&1
    dotnet tool install fable --version 5.18.0 > /dev/null 2>&1 || dotnet tool install fable --version 5.18.0 --add-source ~/.nuget/packages/fable/5.18.0 > /dev/null 2>&1
    proj="$(ls *.fsproj | head -1)"
    if dotnet fable "$proj" --outDir out 2>&1 | grep -q "Fable compilation finished"; then echo "ok   $ex (real Fable compiles it)"; else echo "FAIL $ex"; dotnet fable "$proj" --outDir out 2>&1 | grep -E "error" | head -5; fi )
done
