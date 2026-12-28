// Emits F# model source for Feliz's Html/prop/style from the real assembly (run by scripts/gen_feliz_model.py).
#r "/Users/klofberg/.nuget/packages/fable.core/5.0.0/lib/netstandard2.0/Fable.Core.dll"
#r "/Users/klofberg/.nuget/packages/fable.react.types/18.4.0/lib/netstandard2.0/Fable.React.Types.dll"
#r "/Users/klofberg/.nuget/packages/fable.react/7.4.3/lib/netstandard2.0/Fable.React.dll"
#r "/Users/klofberg/.nuget/packages/fable.browser.dom/2.4.4/lib/netstandard2.0/Browser.Dom.dll"
#r "/Users/klofberg/.nuget/packages/fable.browser.event/1.4.4/lib/netstandard2.0/Browser.Event.dll"
#r "/Users/klofberg/.nuget/packages/fable.browser.blob/1.1.4/lib/netstandard2.0/Browser.Blob.dll"
#r "/Users/klofberg/.nuget/packages/fable.browser.webstorage/1.0.4/lib/netstandard2.0/Browser.WebStorage.dll"
#r "/Users/klofberg/.nuget/packages/fable.browser.gamepad/1.0.3/lib/netstandard2.0/Browser.Gamepad.dll"
#r "/Users/klofberg/.nuget/packages/feliz/3.3.3/lib/netstandard2.0/Feliz.dll"
open System
open System.Reflection
open System.Collections.Generic

let asm = typeof<Feliz.Html>.Assembly
let allTypes =
    try asm.GetTypes() with :? ReflectionTypeLoadException as e -> e.Types |> Array.filter (fun t -> not (isNull t))
let byName (n: string) = allTypes |> Array.tryFind (fun t -> t.FullName = n)

let browserTypes = HashSet<string>()
let opaque = HashSet<string>()   // other opaque types referenced (e.g. ICssUnit)

let rec tyStr (t: Type) : string option =
    if t.IsByRef then None
    elif t.IsGenericParameter then Some ("'" + t.Name)
    else
    match (if t.IsGenericType then "" else (match t.FullName with null -> "" | n -> n)) with
    | "System.String" -> Some "string"
    | "System.Int32" -> Some "int"
    | "System.Double" -> Some "float"
    | "System.Boolean" -> Some "bool"
    | "System.Void" | "Microsoft.FSharp.Core.Unit" -> Some "unit"
    | "Feliz.IReactProperty" -> Some "IReactProperty"
    | "Feliz.IStyleAttribute" -> Some "IStyleAttribute"
    | "Fable.React.ReactElement" -> Some "ReactElement"
    | "Feliz.Styles.ICssUnit" -> opaque.Add "ICssUnit" |> ignore; Some "ICssUnit"
    | n when n.StartsWith "Browser.Types." ->
        let short = n.Substring("Browser.Types.".Length)
        if short.Contains "+" || short.Contains "`" then None
        else browserTypes.Add short |> ignore; Some short
    | _ when t.IsGenericType ->
        let d = t.GetGenericTypeDefinition().FullName
        let args = t.GetGenericArguments() |> Array.map tyStr
        if args |> Array.exists Option.isNone then None
        else
            let a = args |> Array.map Option.get
            match d with
            | "Microsoft.FSharp.Collections.FSharpList`1" | "System.Collections.Generic.IEnumerable`1" | "System.Collections.Generic.List`1" -> Some (sprintf "%s list" (if a.[0].Contains " " then "(" + a.[0] + ")" else a.[0]))
            | "Microsoft.FSharp.Core.FSharpOption`1" -> Some (sprintf "%s option" (if a.[0].Contains " " then "(" + a.[0] + ")" else a.[0]))
            | "Microsoft.FSharp.Core.FSharpFunc`2" -> Some (sprintf "(%s -> %s)" a.[0] a.[1])
            | _ -> None
    | _ -> None

let keywords = set [ "type"; "class"; "end"; "done"; "to"; "of"; "in"; "as"; "base"; "begin"; "default"; "fixed"; "global"; "process"; "select"; "sig"; "val"; "when"; "with"; "yield"; "const"; "constraint"; "component"; "include"; "mixin"; "parallel"; "params"; "pure"; "sealed"; "tailcall"; "trait"; "virtual"; "atomic"; "break"; "checked"; "constructor"; "eager"; "event"; "external"; "functor"; "measure"; "method"; "mutable"; "object"; "protected"; "volatile"; "asr"; "land"; "lor"; "lsl"; "lsr"; "lxor"; "mod"; "sig"; "namespace"; "module"; "member"; "function"; "fun"; "match"; "new"; "null"; "open"; "or"; "override"; "private"; "public"; "rec"; "return"; "static"; "struct"; "then"; "try"; "use"; "void"; "while"; "downcast"; "upcast"; "abstract"; "and"; "assert"; "delegate"; "do"; "downto"; "elif"; "else"; "exception"; "extern"; "false"; "finally"; "for"; "if"; "inherit"; "inline"; "interface"; "internal"; "lazy"; "let"; "not"; "true" ]
let ident (n: string) = if keywords.Contains n then "``" + n + "``" else n
let pname (n: string) = if String.IsNullOrEmpty n then "value" else (if keywords.Contains n then n + "_" else n)

let emitMembers (t: Type) (ret: string) (lines: List<string>) =
    let ms = t.GetMethods(BindingFlags.Public ||| BindingFlags.Static ||| BindingFlags.DeclaredOnly)
    for m in ms |> Array.sortBy (fun m -> m.Name) do
        if not m.IsSpecialName || m.Name.StartsWith "get_" then
            let isProp = m.Name.StartsWith "get_" && m.GetParameters().Length = 0
            let name = if isProp then m.Name.Substring 4 else m.Name
            if not (name.Contains "`") then
                if isProp then
                    match tyStr m.ReturnType with
                    | Some r when r = "IReactProperty" || r = "IStyleAttribute" || r = "ICssUnit" -> lines.Add (sprintf "    static member %s : %s = jsNative" (ident name) r)
                    | _ -> ()
                else
                    let ps = m.GetParameters() |> Array.map (fun p -> tyStr p.ParameterType |> Option.map (fun ty -> (pname p.Name, ty)))
                    let genArgs = if m.IsGenericMethod then m.GetGenericArguments() |> Array.map (fun g -> "'" + g.Name) else [||]
                    match tyStr m.ReturnType with
                    | Some r when ps |> Array.forall Option.isSome && ps.Length > 0 ->
                        let ps = ps |> Array.map Option.get
                        let plist = ps |> Array.map (fun (n, ty) -> sprintf "%s: %s" n ty) |> String.concat ", "
                        lines.Add (sprintf "    static member %s (%s) : %s = jsNative" (ident name) plist r)
                    | _ -> ()

let out = List<string>()
// nested "module" types: propModule+X / styleModule+X -> static properties returning IReactProperty / IStyleAttribute
let nested (modName: string) (ret: string) =
    let prefix = modName + "+"
    for t in allTypes |> Array.filter (fun t -> t.FullName.StartsWith ("Feliz." + prefix) && not (t.FullName.Substring(("Feliz." + prefix).Length).Contains "+")) |> Array.sortBy (fun t -> t.Name) do
        let props = List<string>()
        let ps = t.GetProperties(BindingFlags.Public ||| BindingFlags.Static ||| BindingFlags.DeclaredOnly)
        for p in ps |> Array.sortBy (fun p -> p.Name) do
            match tyStr p.PropertyType with
            | Some r when r = ret -> props.Add (sprintf "        static member %s : %s = jsNative" (ident p.Name) r)
            | _ -> ()
        let ms = t.GetMethods(BindingFlags.Public ||| BindingFlags.Static ||| BindingFlags.DeclaredOnly)
        for m in ms |> Array.sortBy (fun m -> m.Name) do
            if not m.IsSpecialName then
                let ps = m.GetParameters() |> Array.map (fun p -> tyStr p.ParameterType |> Option.map (fun ty -> (pname p.Name, ty)))
                match tyStr m.ReturnType with
                | Some r when r = ret && ps.Length > 0 && ps |> Array.forall Option.isSome ->
                    let ps = ps |> Array.map Option.get
                    props.Add (sprintf "        static member %s (%s) : %s = jsNative" (ident m.Name) (ps |> Array.map (fun (n, ty) -> sprintf "%s: %s" n ty) |> String.concat ", ") r)
                | _ -> ()
        if props.Count > 0 && not (t.Name.Contains "`") then
            out.Add "    [<Erase>]"
            out.Add (sprintf "    type %s =" (ident t.Name))
            out.AddRange props

let header = List<string>()
let typeBlock (tname: string) (ret: string) (ty: Type) =
    let lines = List<string>()
    emitMembers ty ret lines
    header.Add "[<Erase>]"
    header.Add (sprintf "type %s =" tname)
    header.AddRange lines
    header.Add ""

match byName "Feliz.prop" with
| Some t -> typeBlock "prop" "IReactProperty" t
| None -> eprintfn "Feliz.prop not loadable"
typeBlock "style" "IStyleAttribute" (byName "Feliz.style").Value
match byName "Feliz.length" with
| Some t -> typeBlock "length" "ICssUnit" t
| None -> eprintfn "Feliz.length not loadable"
out.Insert(0, "module prop =")
let propNested = List<string>(out)
out.Clear()
nested "propModule" "IReactProperty"
let propMod = List<string>(out)
out.Clear()
nested "styleModule" "IStyleAttribute"
let styleMod = List<string>(out)

for l in header do printfn "%s" l
printfn "module prop ="
for l in propMod do printfn "%s" l
printfn ""
printfn "module style ="
for l in styleMod do printfn "%s" l
eprintfn "BROWSER: %s" (String.Join(" ", browserTypes))
eprintfn "OPAQUE: %s" (String.Join(" ", opaque))
