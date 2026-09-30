module Probe
open Feliz
open Elmish
open Elmish.React

type Model = { Count: int }
type Msg = Increment | Decrement

let init () : Model * Cmd<Msg> = { Count = 0 }, Cmd.none

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | Increment -> { model with Count = model.Count + 1 }, Cmd.none
    | Decrement -> { model with Count = model.Count - 1 }, Cmd.none

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    Html.div [
        prop.className "counter"
        prop.children [
            Html.button [ prop.onClick (fun _ -> dispatch Decrement); prop.text "-" ]
            Html.span (string model.Count)
            Html.div []
            Html.div [ Html.text "x" ]
            Html.input [ prop.onChange (fun (s: string) -> ()) ]
            Html.button [ prop.onClick (fun _ -> dispatch Increment); prop.text "+" ]
        ]
    ]

Program.mkProgram init update view
|> Program.withReactBatched "root"
|> Program.run
