#!/bin/bash
# Pack the Elc.* packages into a directory (default: ./nupkg), which then works as a local NuGet feed.
# Needs dotnet. Publishing is a `dotnet nuget push` of the files it writes.
# usage: packages/pack.sh [output-dir]
set -eu
ROOT="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:-$ROOT/nupkg}"
mkdir -p "$OUT"
for id in Elc.Feliz Elc.Elmish Elc.Elmish.React; do
  dotnet pack "$ROOT/$id/$id.csproj" -c Release -o "$OUT" --nologo -v:q
done
ls "$OUT"/*.nupkg
