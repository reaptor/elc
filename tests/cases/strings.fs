module Strings

let greet (name: string) : string = $"Hello, {name}!"
let describe (n: int) (x: float) : string = $"{n} items at {x}"

printfn "%s" (greet "world")
printfn "%s" (describe 3 2.5)
printfn "%s" (sprintf "%s has %d items (%.1f%%)" "cart" 3 45.678)
printfn "%d" "hello".Length
let private s = "  padded  "
printfn "[%s]" (s.Trim())
printfn "%s" ("MiXed".ToUpper() + "MiXed".ToLower())
printfn "%b %b %b" ("hello".Contains "ell") ("hello".StartsWith "he") ("hello".EndsWith "lo")
printfn "%s" ("a-b-c".Replace("-", "+"))
printfn "%s" (String.concat ", " [ "x"; "y"; "z" ])
printfn "%s" (String.replicate 3 "ab")
printfn "%s" (string 42 + string 1.5 + string true + string 'c')
printfn "%c" 'x'
printfn "%s" ("multi\nline".Replace("\n", "|"))
printfn "%d" (String.length "four")
printfn "%s" ("abc".Substring 1)
printfn "%b" ("abc" = "abc")
printfn "%b" ("abc" <> "abd")
printfn "%d" ("abc".IndexOf "c")
