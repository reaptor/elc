// expect: can only be called with all of its arguments
module M

open Fable.Core
open Feliz

[<Erase>]
type Lib =
    [<ReactComponent("Badge", "some-lib")>]
    static member Badge(text: string) : ReactElement = React.Imported()

let badges (xs: string list) : ReactElement list = List.map Lib.Badge xs
