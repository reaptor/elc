namespace Elmish

open Feliz
open Fable.Core

type Dispatch<'msg> = 'msg -> unit
type Sub<'msg> = Dispatch<'msg> -> unit
type Cmd<'msg> = Sub<'msg> list

type Program<'arg, 'model, 'msg, 'view> = class end

module Cmd =
    let none<'msg> : Cmd<'msg> = jsNative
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

module Program =
    let mkProgram (init: 'arg -> 'model * Cmd<'msg>) (update: 'msg -> 'model -> 'model * Cmd<'msg>) (view: 'model -> Dispatch<'msg> -> 'view) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let mkSimple (init: 'arg -> 'model) (update: 'msg -> 'model -> 'model) (view: 'model -> Dispatch<'msg> -> 'view) : Program<'arg, 'model, 'msg, 'view> = jsNative
    let run (program: Program<unit, 'model, 'msg, 'view>) : unit = jsNative

namespace Elmish.React

open Feliz
open Elmish

module Program =
    let withReactBatched (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative
    let withReactSynchronous (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative
