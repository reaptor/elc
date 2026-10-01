module App

open Feliz
open Elmish
open Elmish.React
open Colorful

type Model =
    {
        Color: string
        Overlay: string
        Saved: string list
    }

type Msg =
    | SetColor of string
    | SetOverlay of string
    | Save

let init () : Model * Cmd<Msg> =
    {
        Color = "#3b82f6"
        Overlay = "rgba(250, 204, 21, 0.5)"
        Saved = []
    },
    Cmd.none

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | SetColor c -> { model with Color = c }, Cmd.none
    | SetOverlay c -> { model with Overlay = c }, Cmd.none
    | Save ->
        { model with
            Saved = model.Color :: List.filter (fun c -> c <> model.Color) model.Saved
        },
        Cmd.none

let swatch (color: string) : ReactElement =
    Html.div [ prop.className "swatch"; prop.style [ style.backgroundColor color ] ]

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    Html.main
        [
            prop.className "app"
            prop.children
                [
                    Html.h1 "react-colorful from npm, driven by Elmish"
                    Html.div
                        [
                            prop.className "pickers"
                            prop.children
                                [
                                    Colorful.HexColorPicker(model.Color, SetColor >> dispatch)
                                    RgbaPicker
                                        {|
                                            color = model.Overlay
                                            onChange = SetOverlay >> dispatch
                                        |}
                                ]
                        ]
                    Html.div
                        [
                            prop.className "row"
                            prop.children
                                [
                                    swatch model.Color
                                    Colorful.HexColorInput(
                                        model.Color,
                                        SetColor >> dispatch,
                                        prefixed = true,
                                        className = "hex"
                                    )
                                    Html.button [ prop.onClick (fun _ -> dispatch Save); prop.text "Save" ]
                                    Html.span [ prop.className "overlay"; prop.text model.Overlay ]
                                ]
                        ]
                    Html.ul
                        [
                            prop.className "saved"
                            prop.children
                                [
                                    for c in model.Saved ->
                                        Html.li
                                            [
                                                prop.key c
                                                prop.onClick (fun _ -> dispatch (SetColor c))
                                                prop.children [ swatch c; Html.code c ]
                                            ]
                                ]
                        ]
                ]
        ]

Program.mkProgram init update view
|> Program.withReactBatched "root"
|> Program.run
