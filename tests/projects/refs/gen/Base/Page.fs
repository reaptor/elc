namespace Lib

type Page<'model> = { Init: unit -> 'model; Show: 'model -> string }

module Page =
    let from (init: unit -> 'model) (show: 'model -> string) : Page<'model> = { Init = init; Show = show }
