module App

open Feliz
open Elmish
open Elmish.React
open Types

let init () : Model * Cmd<Msg> =
    { Todos = [ { Id = 1; Title = "Write an F# app"; Done = true }
                { Id = 2; Title = "Compile it with elc"; Done = false } ]
      Input = ""
      Filter = All
      NextId = 3 },
    Cmd.none

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | SetInput text -> { model with Input = text }, Cmd.none
    | Add ->
        if model.Input.Trim() = "" then
            model, Cmd.none
        else
            let todo = { Id = model.NextId; Title = model.Input.Trim(); Done = false }
            { model with Todos = model.Todos @ [ todo ]; Input = ""; NextId = model.NextId + 1 }, Cmd.none
    | Toggle id ->
        let toggle (t: Todo) = if t.Id = id then { t with Done = not t.Done } else t
        { model with Todos = List.map toggle model.Todos }, Cmd.none
    | Remove id -> { model with Todos = List.filter (fun t -> t.Id <> id) model.Todos }, Cmd.none
    | SetFilter f -> { model with Filter = f }, Cmd.none
    | ClearCompleted -> { model with Todos = List.filter (fun t -> not t.Done) model.Todos }, Cmd.none

let private todoItem (dispatch: Msg -> unit) (todo: Todo) : ReactElement =
    Html.li [
        prop.key todo.Id
        prop.className (if todo.Done then [ "todo"; "done" ] else [ "todo" ])
        prop.children [
            Html.input [
                prop.type'.checkbox
                prop.isChecked todo.Done
                prop.onChange (fun (_: bool) -> dispatch (Toggle todo.Id))
            ]
            Html.span todo.Title
            Html.button [ prop.text "x"; prop.onClick (fun _ -> dispatch (Remove todo.Id)) ]
        ]
    ]

let private filterButton (current: Filter) (dispatch: Msg -> unit) (f: Filter) : ReactElement =
    let isCurrent = current = f
    Html.button [
        prop.text (filterName f)
        prop.disabled isCurrent
        prop.onClick (fun _ -> dispatch (SetFilter f))
    ]

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    let remaining = model.Todos |> List.filter (fun t -> not t.Done) |> List.length
    Html.div [
        prop.className "app"
        prop.style [ style.padding 16; style.display.flex; style.flexDirection.column; style.maxWidth (length.px 480) ]
        prop.children [
            Html.h1 "Todos"
            Html.div [
                Html.input [
                    prop.placeholder "What needs to be done?"
                    prop.value model.Input
                    prop.onChange (fun (s: string) -> dispatch (SetInput s))
                ]
                Html.button [ prop.text "Add"; prop.onClick (fun _ -> dispatch Add) ]
            ]
            Html.ul (visible model.Filter model.Todos |> List.map (todoItem dispatch))
            Html.p (sprintf "%d item%s left" remaining (if remaining = 1 then "" else "s"))
            Html.div (List.map (filterButton model.Filter dispatch) [ All; Active; Completed ])
            Html.button [ prop.text "Clear completed"; prop.onClick (fun _ -> dispatch ClearCompleted) ]
        ]
    ]

Program.mkProgram init update view
|> Program.withReactBatched "root"
|> Program.run
