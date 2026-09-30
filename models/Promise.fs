module Promise

open Fable.Core

let lift (value: 'T) : JS.Promise<'T> = jsNative
let reject (reason: exn) : JS.Promise<'T> = jsNative
let sleep (milliseconds: int) : JS.Promise<unit> = jsNative
let map (fn: 'T -> 'U) (p: JS.Promise<'T>) : JS.Promise<'U> = jsNative
let bind (fn: 'T -> JS.Promise<'U>) (p: JS.Promise<'T>) : JS.Promise<'U> = jsNative
let catch (fn: exn -> 'T) (p: JS.Promise<'T>) : JS.Promise<'T> = jsNative
let iter (fn: 'T -> unit) (p: JS.Promise<'T>) : unit = jsNative
let start (p: JS.Promise<'T>) : unit = jsNative
let create (fn: ('T -> unit) -> (exn -> unit) -> unit) : JS.Promise<'T> = jsNative
