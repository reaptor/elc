namespace Elmish

open Fable.Core

type Dispatch<'msg> = 'msg -> unit
type Effect<'msg> = Dispatch<'msg> -> unit
type Cmd<'msg> = Effect<'msg> list
type SubId = string list
type Subscribe<'msg> = Dispatch<'msg> -> System.IDisposable
type Sub<'msg> = (SubId * Subscribe<'msg>) list

type Program<'arg, 'model, 'msg, 'view> = class end

module Cmd =
    let none<'msg> : Cmd<'msg> = jsNative
    let ofEffect (effect: Effect<'msg>) : Cmd<'msg> = jsNative
    let ofMsg (msg: 'msg) : Cmd<'msg> = jsNative
    let batch (cmds: Cmd<'msg> list) : Cmd<'msg> = jsNative
    let map (f: 'a -> 'msg) (cmd: Cmd<'a>) : Cmd<'msg> = jsNative

module Cmd =
    module OfFunc =
        let either (task: 'a -> 'r) (arg: 'a) (ofSuccess: 'r -> 'msg) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative
        let perform (task: 'a -> 'r) (arg: 'a) (ofSuccess: 'r -> 'msg) : Cmd<'msg> = jsNative
        let attempt (task: 'a -> unit) (arg: 'a) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative
    module OfAsync =
        let either (task: 'a -> Async<'r>) (arg: 'a) (ofSuccess: 'r -> 'msg) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative
        let perform (task: 'a -> Async<'r>) (arg: 'a) (ofSuccess: 'r -> 'msg) : Cmd<'msg> = jsNative
        let attempt (task: 'a -> Async<unit>) (arg: 'a) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative
    module OfPromise =
        let either (task: 'a -> JS.Promise<'r>) (arg: 'a) (ofSuccess: 'r -> 'msg) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative
        let perform (task: 'a -> JS.Promise<'r>) (arg: 'a) (ofSuccess: 'r -> 'msg) : Cmd<'msg> = jsNative
        let attempt (task: 'a -> JS.Promise<unit>) (arg: 'a) (ofError: exn -> 'msg) : Cmd<'msg> = jsNative

module Sub =
    let none<'msg> : Sub<'msg> = jsNative
    let batch (subs: Sub<'msg> list) : Sub<'msg> = jsNative
    let map (idPrefix: string) (f: 'a -> 'msg) (sub: Sub<'a>) : Sub<'msg> = jsNative

module Program =
    let mkProgram (init: 'arg -> 'model * Cmd<'msg>) (update: 'msg -> 'model -> 'model * Cmd<'msg>) (view: 'model -> Dispatch<'msg> -> 'view) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let mkSimple (init: 'arg -> 'model) (update: 'msg -> 'model -> 'model) (view: 'model -> Dispatch<'msg> -> 'view) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let withSubscription (subscribe: 'model -> Sub<'msg>) (program: Program<'arg, 'model, 'msg, 'view>) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let withErrorHandler (onError: string * exn -> unit) (program: Program<'arg, 'model, 'msg, 'view>) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let run (program: Program<unit, 'model, 'msg, 'view>) : unit = jsNative
