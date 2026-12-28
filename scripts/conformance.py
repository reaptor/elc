#!/usr/bin/env python3
"""Generate an F# file that checks every entry of the elc models against the real Feliz/Elmish/FSharp.Core.
Usage: scripts/conformance.py && (cd scripts/oracle && dotnet build)   (errors = model entries that differ from reality)"""
import re, sys, pathlib

root = pathlib.Path(__file__).resolve().parent.parent
out = []
out.append("module Conformance")
out.append("open Feliz")
out.append("open Feliz.Styles")
out.append("open Elmish")
out.append("open Elmish.React")
out.append("open Browser.Types")
out.append("")
n = 0

def emit(line):
    global n
    n += 1
    out.append(line)

def split_params(s):
    # split "a: int, b: string -> int" at top-level commas
    parts, depth, cur = [], 0, ""
    for ch in s:
        if ch in "([<": depth += 1
        if ch in ")]>": depth -= 1
        if ch == "," and depth == 0:
            parts.append(cur.strip()); cur = ""
        else:
            cur += ch
    if cur.strip(): parts.append(cur.strip())
    return parts

def gen_members(path):
    cur_type = None
    cur_mod = None
    nested = False
    for line in path.read_text().split("\n"):
        m = re.match(r"^type (\S+) =\s*$", line)
        if m and not line.startswith("type "): pass
        m = re.match(r"^(\s*)type ([\w']+) =\s*$", line)
        if m:
            cur_type = m.group(2)
            nested = bool(m.group(1))
            if not nested:
                cur_mod = None
        m = re.match(r"^module (\w+) =\s*$", line)
        if m: cur_mod = m.group(1)
        m = re.match(r"^\s*static member ([\w']+) \((.*)\) : (.+) = jsNative\s*$", line)
        if m:
            name, params, ret = m.groups()
            ps = split_params(params)
            args = []
            ok = True
            for p in ps:
                mm = re.match(r"^\??([\w']+): (.+)$", p)
                if not mm: ok = False; break
                args.append(f"(Unchecked.defaultof<{mm.group(2)}>)")
            if not ok: continue
            typ = cur_type
            prefix = f"{cur_mod}." if cur_mod and nested else ""
            emit(f"let _m{n} : {ret} = {prefix}{typ}.{name}({', '.join(args)})" if typ not in ("type'",) else f"let _m{n} : {ret} = prop.type'.{name}")
            continue
        m = re.match(r"^\s*static member ([\w']+) : (.+) = jsNative\s*$", line)
        if m:
            name, ret = m.groups()
            prefix = f"{cur_mod}." if cur_mod and nested else ""
            emit(f"let _m{n} : {ret} = {prefix}{cur_type}.{name}")

def gen_module_fns(path, module_prefix_map=None):
    cur_mod = None
    for line in path.read_text().split("\n"):
        m = re.match(r"^module (\w+) =\s*$", line)
        if m: cur_mod = m.group(1); continue
        m = re.match(r"^    let (\w+)(<[^>]*>)? (.*?) : (.+?)(?: when .*)? = jsNative\s*$", line)
        if m and cur_mod:
            name, _, params, ret = m.groups()
            ptys = re.findall(r"\((\w+): ([^()]*(?:\([^()]*\)[^()]*)*)\)", params)
            tys = [t for _, t in ptys]
            sig = " -> ".join([f"({t})" for t in tys] + [f"({ret})"]) if tys else ret
            emit(f"let _f{n} : {sig} = {cur_mod}.{name}")

# the Feliz and Elmish models are packages now (packages/)
packages = root / "packages"
gen_members(packages / "Elc.Feliz" / "elc" / "Feliz.fs")
for f in [packages / "Elc.Elmish" / "elc" / "Elmish.fs", packages / "Elc.Elmish.React" / "elc" / "ElmishReact.fs", root / "models" / "FSharpCore.fs"]:
    gen_module_fns(f)

oracle = root / "scripts" / "oracle"
(oracle / "Conformance.fs").write_text("\n".join(out) + "\n")
print(f"generated {n} checks into scripts/oracle/Conformance.fs")
