module Types

type Filter =
    | All
    | Active
    | Completed

type Todo = { Id: int; Title: string; Done: bool }

type Model =
    { Todos: Todo list
      Input: string
      Filter: Filter
      NextId: int }

type Msg =
    | SetInput of string
    | Add
    | Toggle of int
    | Remove of int
    | SetFilter of Filter
    | ClearCompleted

let filterName (f: Filter) : string =
    match f with
    | All -> "All"
    | Active -> "Active"
    | Completed -> "Completed"

let visible (filter: Filter) (todos: Todo list) : Todo list =
    match filter with
    | All -> todos
    | Active -> todos |> List.filter (fun t -> not t.Done)
    | Completed -> todos |> List.filter (fun t -> t.Done)
