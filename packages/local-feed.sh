#!/bin/bash
# For the scripts that build with dotnet before the Elc.* packages are on nuget.org: pack them, and make the
# project in the current directory restore them from that feed.
# Source it from the project's directory: it writes nuget.config there and exports NUGET_PACKAGES.
PACKAGES_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ELC_FEED="$(mktemp -d)"
"$PACKAGES_DIR/pack.sh" "$ELC_FEED" > /dev/null
# a package cache of its own: the global one would keep serving an older Elc.* 0.1.0 after the sources changed
export NUGET_PACKAGES="${TMPDIR:-/tmp}/elc-check-nuget-packages"
mkdir -p "$NUGET_PACKAGES"
rm -rf "$NUGET_PACKAGES"/elc.*
cat > nuget.config <<XML
<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <packageSources>
    <clear />
    <add key="elc-local" value="$ELC_FEED" />
    <add key="nuget.org" value="https://api.nuget.org/v3/index.json" />
  </packageSources>
</configuration>
XML
