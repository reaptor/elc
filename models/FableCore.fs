namespace Fable.Core

// Attributes are recognised by name by the compiler; nothing to declare here except helpers.
// `jsNative` and `!!` are special-cased by the checker.
module JsInterop =
    let (!!) (x: 'a) : 'b = jsNative
    let importDefault<'T> (path: string) : 'T = jsNative
    let importAll<'T> (path: string) : 'T = jsNative
    let import<'T> (selector: string) (path: string) : 'T = jsNative
    let importSideEffects (path: string) : unit = jsNative
    let createObj (kvs: (string * obj) list) : obj = jsNative

module JS =
    type Promise<'T> = class end

module Async =
    let AwaitPromise (promise: JS.Promise<'T>) : Async<'T> = jsNative
    let StartAsPromise (computation: Async<'T>) : JS.Promise<'T> = jsNative

namespace System

// What a subscription returns. At runtime: any object with a `Dispose()` method.
type IDisposable = class end

namespace System.Threading.Tasks

type Task<'T> = class end
