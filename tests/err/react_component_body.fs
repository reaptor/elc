// expect: must have `React.Imported()` as its body
module M

open Fable.Core
open Feliz

[<Erase>]
type Lib =
    [<ReactComponent("Button", "some-lib")>]
    static member Button(text: string) : ReactElement = Html.span [ Html.text text ]
