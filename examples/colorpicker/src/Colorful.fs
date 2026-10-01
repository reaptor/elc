/// Bindings for react-colorful (https://github.com/omgovich/react-colorful), installed with `bun add react-colorful`.
/// Written the way Feliz 3 documents it, so the same file builds with Fable.
module Colorful

open Fable.Core
open Feliz

[<Erase>]
type Colorful =
    [<ReactComponent("HexColorPicker", "react-colorful")>]
    static member HexColorPicker(color: string, onChange: string -> unit, ?className: string) : ReactElement =
        React.Imported()

    [<ReactComponent("HexColorInput", "react-colorful")>]
    static member HexColorInput
        (color: string, onChange: string -> unit, ?prefixed: bool, ?className: string)
        : ReactElement =
        React.Imported()

/// The same kind of binding on a `let`, with the props given as one anonymous record.
[<ReactComponent(import = "RgbaStringColorPicker", from = "react-colorful")>]
let RgbaPicker
    (props:
        {|
            color: string
            onChange: string -> unit
        |})
    : ReactElement =
    React.Imported()
