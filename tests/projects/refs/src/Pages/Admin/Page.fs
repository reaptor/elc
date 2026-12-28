module Refs.Pages.Admin.Page

open Lib
open Refs.Shared
open Refs.Pages

type Model = { Name: string }

type Msg =
    | LayoutMsg of Admin.Layout.Msg

let init () : Model = { Name = "users" }

let show (m: Model) : string = sprintf "%s page %s" Admin.Layout.title m.Name

let page (shared: SharedModel) : Page<Model> = Page.from init (fun (m: Model) -> show m + " for " + shared.User)
