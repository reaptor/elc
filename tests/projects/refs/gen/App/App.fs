module Lib.Refs.App

open Lib
open Refs
open Refs.Shared

// `Refs.Pages…` is the root namespace `Refs`, not `Lib.Refs` (this module's own namespace), in types and values
type Models =
    { Home: Refs.Pages.Page.Model
      Admin: Refs.Pages.Admin.Page.Model }

let private shared = Shared.init ()
let private home = Refs.Pages.Page.page shared
let private admin = Refs.Pages.Admin.Page.page shared

let private models : Models = { Home = home.Init (); Admin = admin.Init () }

printfn "%s" (home.Show models.Home)
printfn "%s" (admin.Show models.Admin)
