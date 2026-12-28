#!/usr/bin/env python3
"""Regenerate Elc.Feliz/elc/Feliz.fs (the Feliz model, with the Browser.Types it names in front) from the real Feliz
   assembly (dev-time tool; needs dotnet + NuGet cache). From packages/:
   cd scripts/oracle && dotnet fsi dump.fsx Feliz.Html > html_dump.txt && dotnet fsi dump_feliz.fsx > feliz_generated.txt 2> feliz_generated.err
   then: python3 scripts/gen_feliz_model.py"""
import re, pathlib, collections
root = pathlib.Path(__file__).resolve().parent.parent
oracle = root / "scripts/oracle"

# ---- Html (from reflection dump of Feliz.Html)
ov = collections.OrderedDict()
for l in (oracle / "html_dump.txt").read_text().split("\n"):
    m = re.match(r"^  ([\w']+)\((.*)\)$", l)
    if m:
        ov.setdefault(m.group(1), []).append(m.group(2))
html = ["[<Erase>]", "type Html ="]
for name, ps in sorted(ov.items()):
    if name == "get_none":
        html.append("    static member none : ReactElement = jsNative")
        continue
    if name in ("textf", "base'", "use'", "text'"):
        continue
    for p in ps:
        t = re.sub(r"^\w+:", "", p)
        simple = {"FSharpList<IReactProperty>": "IReactProperty list", "String": "string", "Int32": "int", "Double": "float", "Boolean": "bool", "ReactElement": "ReactElement"}
        if t == "FSharpList<IReactProperty>":
            html.append(f"    static member {name} (xs: IReactProperty list) : ReactElement = jsNative")
        elif t in simple:
            html.append(f"    static member {name} (value: {simple[t]}) : ReactElement = jsNative")
        elif re.match(r"^[a-z]\d*$", t):
            html.append("    [<LowPriority>]")
            html.append(f"    static member {name} (children: ReactElement list) : ReactElement = jsNative")
html.append("")

# ---- prop / style / length (from reflection)
gen = (oracle / "feliz_generated.txt").read_text().split("\n")
out_gen = []
for line in gen:
    m = re.match(r"^    static member onChange \(handler: \(([\w ]+) -> unit\)\) : IReactProperty", line)
    if m:
        kind = {"string": "String", "bool": "Bool", "float": "Float", "int": "Int", "Event": "Event", "File": "File", "File list": "FileList"}.get(m.group(1), m.group(1))
        out_gen.append(f'    [<CompiledName("onChange{kind}")>]')
    out_gen.append(line)

header = """namespace Feliz.Styles

type ICssUnit = class end

namespace Feliz

open Browser.Types
open Feliz.Styles

type ReactElement = class end
type IReactProperty = class end
type IStyleAttribute = class end

/// Placeholder body of an imported component binding: `[<ReactComponent("Name", "package")>] static member X (...) : ReactElement = React.Imported()`.
/// Hooks and the rest of Feliz's React API are not modelled (NOT SUPPORTED IN ELC).
[<Erase>]
type React =
    static member Imported () : ReactElement = jsNative

"""
# ---- Browser types: in the same file, because a model file binds to the .js next to it and these have none
err = (oracle / "feliz_generated.err").read_text()
m = re.search(r"BROWSER: (.*)", err)
names = sorted(set(m.group(1).split())) if m else []
browser = "namespace Browser.Types\n\n" + "".join(f"type {n} = class end\n" for n in names)
(root / "Elc.Feliz/elc/Feliz.fs").write_text(browser + "\n" + header + "\n".join(html) + "\n" + "\n".join(out_gen) + "\n")
print("Feliz.fs lines:", len((header + "\n".join(html) + "\n" + "\n".join(out_gen)).split("\n")), "browser types:", len(names))
