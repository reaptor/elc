module Refs.Shared

type SharedModel = { User: string }

let init () : SharedModel = { User = "guest" }
