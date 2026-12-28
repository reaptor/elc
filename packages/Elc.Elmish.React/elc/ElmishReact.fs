namespace Elmish.React

open Feliz
open Elmish

module Program =
    let withReactBatched (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative
    let withReactSynchronous (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative

// Fable.Elmish.HMR shadows these three so a program keeps its state across hot module replacement under Vite.
// elc's dev server does that itself (the `replace` of Elc.Elmish's loop), so here they are the plain functions.
namespace Elmish.HMR

open Feliz
open Elmish

module Program =
    let withReactBatched (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative
    let withReactSynchronous (placeholderId: string) (program: Program<'arg, 'model, 'msg, ReactElement>) : Program<'arg, 'model, 'msg, ReactElement> = jsNative
    let run (program: Program<unit, 'model, 'msg, 'view>) : unit = jsNative
