module Interop

open Fable.Core
open Fable.Core.JsInterop

[<Emit("$0.toUpperCase()")>]
let shout (s: string) : string = jsNative

[<Emit("console.log($0)")>]
let log (x: string) : unit = jsNative

[<Emit("$0 + $1")>]
let addInts (a: int) (b: int) : int = jsNative

[<Global("Math")>]
let math : obj = jsNative

[<Emit("Math.max($0, $1)")>]
let maxOf (a: float) (b: float) : float = jsNative

[<Erase>]
type Js =
    [<Emit("Date.now() > 0")>]
    static member nowIsPositive : bool = jsNative
    [<Emit("[$0, $1].join('-')")>]
    static member joinDash (a: string, b: string) : string = jsNative
    [<Emit("$0.repeat($1)")>]
    static member repeat (s: string, ?times: int) : string = jsNative

let toObj (x: int) : obj = !!x
let fromObj (o: obj) : int = !!o

log (shout "hello")
printfn "%d" (addInts 2 3)
printfn "%s" (string (maxOf 1.5 2.5))
printfn "%b" Js.nowIsPositive
printfn "%s" (Js.joinDash ("a", "b"))
printfn "%s" (Js.repeat ("ab", 3))
printfn "%d" (fromObj (toObj 7))
