# Packages

elc knows `FSharp.Core`, `Fable.Core` and `Fable.Promise` itself. Everything else a project references with
`<PackageReference>` is a NuGet package that has an `elc/` folder, the way a Fable package has a `fable/` folder.
A reference to a package without one is an error. Feliz and Elmish are such packages: `Elc.Feliz`, `Elc.Elmish`
and `Elc.Elmish.React` (sources in `packages/`).

## The `elc/` folder

```
<Id>.<version>.nupkg
  <Id>.nuspec        for dotnet and Fable; elc never reads it
  elc/
    <Id>.fsproj      the manifest
    Feliz.fs         a model: it has a .js of the same name next to it
    Feliz.js         the JavaScript behind the model's bindings
    feliz_tables.js  any other file the JavaScript imports
    Helpers.fs       no .js next to it: ordinary subset F#
```

**The manifest** is an `.fsproj`, read by the same reader as a project:

- `<Compile Include="…">`: the F# files, in compile order.
- `<PackageReference Include="…" Version="…">`: other packages this one needs. The same rule applies to them
  (an `elc/` folder, an exact version), so the nuspec's dependencies never matter to elc.
- `<NpmDependencies><NpmPackage Name="react" Version="gte 19.0.0 lt 20.0.0" /></NpmDependencies>`: the npm
  packages the JavaScript imports, in Femto's syntax (`gte`, `gt`, `lte`, `lt`).

**A model** is an F# file with a `.js` file of the same name next to it. Its declarations are annotated
signatures whose bodies are `jsNative`; each binds to a member of that JavaScript module, by path: `Html.div` in
`Feliz.fs` is the `div` member of the export `Html` of `Feliz.js` (`[<CompiledName("x")>]` overrides the member
name). Namespaces are not part of the path; modules and types are. Models are loaded before any source file, in
package order, so a model can only name types of the built-in models and of models before it. A model is never
compiled by dotnet, so the model-only attribute `[<LowPriority>]` (the overload F# would pick last) is allowed.

**A source file** (no `.js` next to it) is ordinary subset F#, compiled ahead of the project's own files, with
the rules every source file has.

**The JavaScript** is bundled by Rolldown, together with the npm packages, so it can import:

- npm packages by name (`import { createElement } from "react"`), which must be in the manifest;
- its own files by relative path (`./feliz_tables.js`);
- elc's runtime as `elc:runtime` (what compiled modules call `$`: `listToArray`, `listOfArray`, …; values have
  the representation of [REPR.md](REPR.md));
- a file of another package as `elc:<PackageId>/<file>` (`elc:Elc.Elmish/Elmish.js`). The other package must be
  referenced in the manifest.

Compiled modules import a model's module as `/_elc/npm/_pkg/<PackageId>/<Stem>.js`. It is served from the same
bundle as the npm packages, so a page has one React however many packages use it.

## What a package can rely on

- **Imported components.** `[<ReactComponent("Name", "package")>]` call sites compile to
  `component(Name, props)`, where `component` is an export of the module whose model declares
  `Feliz.ReactElement`.
- **Hot swap.** Before the dev client re-imports the entry module it sets `globalThis.__elc_hot` to `"swap"`
  (the type declarations are unchanged: keep the state) or `"restart"`. A program loop reads and clears it when
  it starts: on `"swap"` it should replace the functions of the running program and keep its state. The loop
  of `Elc.Elmish` does this and publishes the running program as `window.__elc_program`.

## Where packages come from

`elc restore [dir|fsproj] [--root dir]` is the only command that uses the network. `dev`, `build` and `check`
use what is restored and report anything missing with a hint to run it.

- **NuGet.** `https://api.nuget.org/v3-flatcontainer/<id>/<version>/<id>.<version>.nupkg`; only `elc/` is
  unpacked, into `~/.elc/packages/<id>/<version>/` (`ELC_PACKAGES` moves the cache). Versions are exact:
  `Version="1.2.3"` on the reference or a `<PackageVersion>` in `Directory.Packages.props`. When two packages
  reference different versions of a third, the project's own reference decides; without one it is an error.
- **Local sources.** Directories holding `<Id>/elc/` are searched before the cache and match any version:
  `ProjectSpec::package_sources`, then `ELC_PACKAGE_SOURCES` (a path list). This is how a package is developed,
  and how this repository's tests use `packages` (`.cargo/config.toml`).
- **npm.** The requirements are the packages' `<NpmDependencies>` and the `dependencies` of the project's
  `package.json` (not its `devDependencies`).
  - With no package manager in the folder, elc resolves them against the registry: one version per package, the
    highest that satisfies everyone, dependencies and non-optional peers included. Tarballs are checked against
    the registry's sha512 and unpacked flat into `node_modules/`. Install scripts are not run and optional
    dependencies are not installed. Requirements that need two versions of one package are an error.
  - With a package manager's lockfile at the web root (`package-lock.json`, `bun.lock`, `bun.lockb`,
    `yarn.lock`, `pnpm-lock.yaml`), that tool owns `node_modules`. elc installs nothing; it checks what the
    packages need against what is installed and prints the command that adds what is missing.
- **`elc.lock.json`**, at the web root, belongs in version control. It records each NuGet package (version,
  sha512 of the `.nupkg` as first downloaded) and, when elc installed them, each npm package (version, tarball,
  integrity, what it depends on). While it satisfies the requirements nothing is resolved again, and a download
  that does not match it is refused.
- **Mirrors.** `ELC_NUGET_URL` (a flat container) and `ELC_NPM_URL` replace the two registries; a proxy is read
  from `HTTPS_PROXY`. `nuget.config` and `.npmrc` are not read.

## Publishing a package that wraps a real one

The same project must build with dotnet and Fable, which need the real Feliz or Elmish. A wrapper package does
both: it carries the `elc/` folder and depends on the real package in its nuspec, so a project references the
wrapper alone. `packages/<Id>/<Id>.csproj` is such a wrapper (no assembly, `elc/**` packed as content), and
`packages/pack.sh` packs them. A wrapper that needs another wrapper references it twice: in the `.csproj`
for dotnet, and in the manifest for elc.
