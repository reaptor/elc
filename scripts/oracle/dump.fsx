#r "/Users/klofberg/.nuget/packages/fable.core/5.0.0/lib/netstandard2.0/Fable.Core.dll"
#r "/Users/klofberg/.nuget/packages/fable.react.types/18.4.0/lib/netstandard2.0/Fable.React.Types.dll"
#r "/Users/klofberg/.nuget/packages/fable.react/7.4.3/lib/netstandard2.0/Fable.React.dll"
#r "/Users/klofberg/.nuget/packages/feliz/3.3.3/lib/netstandard2.0/Feliz.dll"
open System
open System.Reflection
let asm = typeof<Feliz.Html>.Assembly
let rec tn (t: Type) =
    if t.IsGenericType then
        let n = t.Name.Substring(0, t.Name.IndexOf '`')
        sprintf "%s<%s>" n (t.GetGenericArguments() |> Array.map tn |> String.concat ",")
    else t.Name
let dumpType (name: string) =
    let t = asm.GetType name
    printfn "== %s" name
    t.GetMethods(BindingFlags.Public ||| BindingFlags.Static ||| BindingFlags.DeclaredOnly)
    |> Array.map (fun m -> sprintf "%s(%s)" m.Name (m.GetParameters() |> Array.map (fun p -> (if p.IsOptional then "?" else "") + p.Name + ":" + tn p.ParameterType) |> String.concat ", "))
    |> Array.sort |> Array.iter (printfn "  %s")
for n in fsi.CommandLineArgs |> Array.skip 1 do dumpType n
