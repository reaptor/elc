module Refs.Pages.Page

open Lib
open Refs.Shared
open Refs.Pages

type Model = { Count: int }

type Msg =
    | LayoutMsg of Layout.Msg

let init () : Model = { Count = 1 }

let show (m: Model) : string = sprintf "%s page %d" Layout.title m.Count

// `Page.from` is Lib's module although this file is itself a module named Page; `Page<Model>` is Lib's type
let page (_shared: SharedModel) : Page<Model> = Page.from init show
