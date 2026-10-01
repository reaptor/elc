// expect: The prop `items`|use an array
module M

open Fable.Core
open Feliz

[<Erase>]
type Lib =
    [<ReactComponent("Select", "some-lib")>]
    static member Select(items: string list) : ReactElement = React.Imported()
