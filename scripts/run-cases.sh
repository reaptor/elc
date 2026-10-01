#!/bin/bash
# Differential test: compile each tests/cases/*.fs with elc, run in node, and compare with `dotnet fsi`.
# usage: scripts/run-cases.sh [case-name ...]
# MINIFY=1 runs the minified production bundle instead of the unbundled modules (borrows the Rolldown installed in
# examples/counter/node_modules: run `bun install` there first).
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ELC="$ROOT/target/debug/elc"
[ -x "$ELC" ] || ELC="$ROOT/target/release/elc"
TMP="$(mktemp -d)"
MINIFY="${MINIFY:-}"
NM="$ROOT/examples/counter/node_modules"
if [ -n "$MINIFY" ] && [ ! -d "$NM/rolldown" ]; then echo "MINIFY=1 needs $NM/rolldown (run \`bun install\` in examples/counter)"; exit 2; fi
cases=("$@")
if [ ${#cases[@]} -eq 0 ]; then
  for f in "$ROOT"/tests/cases/*.fs; do cases+=("$(basename "$f" .fs)"); done
fi
pass=0; fail=0
for c in "${cases[@]}"; do
  src="$ROOT/tests/cases/$c.fs"
  dir="$TMP/$c"; mkdir -p "$dir/src"
  cp "$src" "$dir/src/"
  cat > "$dir/P.fsproj" <<XML
<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup><ItemGroup><Compile Include="src/$c.fs" /></ItemGroup></Project>
XML
  flags=(--no-minify)
  if [ -n "$MINIFY" ]; then flags=(); ln -s "$NM" "$dir/node_modules"; fi
  if ! "$ELC" build "$dir" --out "$dir/dist" ${flags[@]+"${flags[@]}"} > "$dir/elc.log" 2>&1; then
    echo "FAIL $c (elc build)"; sed 's/\x1b\[[0-9;]*m//g' "$dir/elc.log" | head -30; fail=$((fail+1)); continue
  fi
  stem="$(echo "${c:0:1}" | tr a-z A-Z)${c:1}"
  ELC_DIST="$dir/dist" node --import "$ROOT/scripts/register.mjs" "$ROOT/scripts/run-entry.mjs" "$stem" > "$dir/node.out" 2> "$dir/node.err"
  if [ -f "$ROOT/tests/cases/$c.expected" ]; then
    cp "$ROOT/tests/cases/$c.expected" "$dir/fsi.out"; : > "$dir/fsi.err"
  else
    printf '#load "%s"\n' "$src" > "$dir/run.fsx"
    DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 dotnet fsi --quiet --exec "$dir/run.fsx" > "$dir/fsi.out" 2> "$dir/fsi.err"
  fi
  if diff -q "$dir/node.out" "$dir/fsi.out" > /dev/null; then
    echo "ok   $c"; pass=$((pass+1))
  else
    echo "FAIL $c (output differs: < node/elc  > dotnet)"; diff "$dir/node.out" "$dir/fsi.out" | head -20; head -5 "$dir/node.err"; head -5 "$dir/fsi.err"; fail=$((fail+1))
  fi
done
echo "passed $pass, failed $fail"
[ $fail -eq 0 ]
