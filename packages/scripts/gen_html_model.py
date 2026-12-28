#!/usr/bin/env python3
"""Regenerate the `Html` type of Elc.Feliz/elc/Feliz.fs from a reflection dump of the real Feliz.Html
(scripts/oracle/html_dump.txt, produced by `dotnet fsi scripts/oracle/dump.fsx Feliz.Html`)."""
import re, collections, pathlib
root = pathlib.Path(__file__).resolve().parent.parent
lines = (root / "scripts/oracle/html_dump.txt").read_text().split("\n")
ov = collections.OrderedDict()
for l in lines:
    m = re.match(r"^  ([\w']+)\((.*)\)$", l)
    if m:
        ov.setdefault(m.group(1), []).append(m.group(2))
out = ["[<Erase>]", "type Html ="]
for name, ps in sorted(ov.items()):
    if name == "get_none":
        out.append("    static member none : ReactElement = jsNative")
        continue
    if name in ("textf", "base'", "use'"):
        continue
    for p in ps:
        t = re.sub(r"^\w+:", "", p)
        if t == "FSharpList<IReactProperty>":
            out.append(f"    static member {name} (xs: IReactProperty list) : ReactElement = jsNative")
        elif t == "String":
            out.append(f"    static member {name} (value: string) : ReactElement = jsNative")
        elif t == "Int32":
            out.append(f"    static member {name} (value: int) : ReactElement = jsNative")
        elif t == "Double":
            out.append(f"    static member {name} (value: float) : ReactElement = jsNative")
        elif t == "Boolean":
            out.append(f"    static member {name} (value: bool) : ReactElement = jsNative")
        elif t == "ReactElement":
            out.append(f"    static member {name} (value: ReactElement) : ReactElement = jsNative")
        elif re.match(r"^[a-z]\d*$", t):
            out.append("    [<LowPriority>]")
            out.append(f"    static member {name} (children: ReactElement list) : ReactElement = jsNative")
block = "\n".join(out) + "\n"
feliz = root / "Elc.Feliz/elc/Feliz.fs"
s = feliz.read_text()
start = s.index("[<Erase>]\ntype Html =")
end = s.index("[<Erase>]\ntype prop =")
feliz.write_text(s[:start] + block + "\n" + s[end:])
print("generated", len(out), "lines;", len(ov), "element names")
