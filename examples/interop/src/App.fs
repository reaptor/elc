module App

open Fable.Core
open Feliz
open Elmish
open Elmish.React

// JS interop with Fable.Core attributes: a local ES module, an inline emit and a browser global.
[<Import("greet", "../greet.js")>]
let greet (name: string) : string = jsNative

[<ImportDefault("../greet.js")>]
let shout (s: string) : string = jsNative

[<Emit("new Date().getFullYear()")>]
let currentYear () : int = jsNative

[<Global("navigator")>]
let navigator : obj = jsNative

type Model = { Message: string; Loading: bool; Log: string list }

type Msg =
    | Load
    | Loaded of string
    | Failed of string
    | Tick

let init () : Model * Cmd<Msg> =
    { Message = greet "elc"; Loading = false; Log = [] }, Cmd.none

let fetchText (url: string) : Async<string> =
    async {
        do! Async.Sleep 300
        return "Loaded asynchronously from " + url
    }

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | Load -> { model with Loading = true }, Cmd.OfAsync.either fetchText "/fake" Loaded (fun ex -> Failed ex.Message)
    | Loaded text -> { model with Loading = false; Message = shout text; Log = text :: model.Log }, Cmd.none
    | Failed err -> { model with Loading = false; Message = "failed: " + err }, Cmd.none
    | Tick -> model, Cmd.none

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    Html.div [
        prop.style [ style.fontFamily "system-ui, sans-serif"; style.padding 24 ]
        prop.children [
            Html.h1 "elc interop"
            Html.p model.Message
            Html.p $"Year: {currentYear ()}"
            Html.button [
                prop.text (if model.Loading then "Loading…" else "Load")
                prop.disabled model.Loading
                prop.onClick (fun _ -> dispatch Load)
            ]
            Html.ul [ for l in model.Log -> Html.li l ]
        ]
    ]

Program.mkProgram init update view
|> Program.withReactBatched "root"
|> Program.run
