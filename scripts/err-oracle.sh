#!/bin/bash
# For every tests/err/*.fs: does the real F# compiler also reject it? (elc may only be *stricter* than F#.)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d)"
for f in "$ROOT"/tests/err/*.fs; do
  c="$(basename "$f" .fs)"
  dir="$TMP/$c"; mkdir -p "$dir"; cp "$f" "$dir/$c.fs"
  cat > "$dir/P.fsproj" <<XML
<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net8.0</TargetFramework><OutputType>Library</OutputType></PropertyGroup>
<ItemGroup><Compile Include="$c.fs" /></ItemGroup>
<ItemGroup><PackageReference Include="Feliz" Version="3.3.3" /><PackageReference Include="Fable.Elmish" Version="4.2.0" /></ItemGroup></Project>
XML
  out="$(cd "$dir" && dotnet build 2>&1)"
  if echo "$out" | grep -q "error FS"; then
    echo "dotnet rejects  $c: $(echo "$out" | grep -o 'error FS[0-9]*: [^[]*' | head -1 | cut -c1-110)"
  else
    echo "dotnet ACCEPTS  $c  (elc is stricter here)"
  fi
done
