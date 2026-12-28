#r "/Users/klofberg/.nuget/packages/fable.core/5.0.0/lib/netstandard2.0/Fable.Core.dll"
#r "/Users/klofberg/.nuget/packages/fable.react.types/18.4.0/lib/netstandard2.0/Fable.React.Types.dll"
#r "/Users/klofberg/.nuget/packages/fable.react/7.4.3/lib/netstandard2.0/Fable.React.dll"
#r "/Users/klofberg/.nuget/packages/feliz/3.3.3/lib/netstandard2.0/Feliz.dll"
let asm = typeof<Feliz.Html>.Assembly
let types = try asm.GetTypes() with :? System.Reflection.ReflectionTypeLoadException as e -> e.Types |> Array.filter (fun t -> not (isNull t))
for t in types do if t.FullName.StartsWith "Feliz.prop" || t.FullName = "Feliz.style" then printfn "%s" t.FullName
printfn "total %d" types.Length
