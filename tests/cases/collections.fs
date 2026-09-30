module Collections

let inventory : Map<string, int> =
    Map.empty |> Map.add "apples" 3 |> Map.add "pears" 5 |> Map.add "figs" 1

let describe (m: Map<string, int>) : string =
    Map.toList m |> List.map (fun (k, v) -> k + "=" + string v) |> String.concat ","

let total (m: Map<string, int>) : int = Map.fold (fun acc _ v -> acc + v) 0 m

let names : Set<string> = Set.ofList [ "b"; "a"; "c"; "a" ]

printfn "%s" (describe inventory)
printfn "%d" (total inventory)
printfn "%d" (Map.count inventory)
printfn "%b %b" (Map.containsKey "figs" inventory) (Map.containsKey "kiwi" inventory)
printfn "%s" (match Map.tryFind "pears" inventory with Some n -> string n | None -> "none")
printfn "%s" (match Map.tryFind "kiwi" inventory with Some n -> string n | None -> "none")
printfn "%d" inventory.["apples"]
printfn "%d" inventory.Count
printfn "%s" (describe (inventory.Add("kiwi", 9)))
printfn "%s" (describe (Map.remove "apples" inventory))
printfn "%s" (describe (Map.map (fun k v -> v * 2) inventory))
printfn "%s" (describe (Map.filter (fun k v -> v > 2) inventory))
printfn "%s" (String.concat "," (Set.toList names))
printfn "%b %b" (Set.contains "a" names) (names.Contains "z")
printfn "%d" names.Count
printfn "%s" (String.concat "," (Set.toList (Set.union names (Set.ofList [ "z"; "a" ]))))
printfn "%s" (String.concat "," (Set.toList (Set.difference names (Set.ofList [ "a" ]))))
printfn "%b" (Map.ofList [ (1, "a"); (2, "b") ] = Map.ofList [ (2, "b"); (1, "a") ])
printfn "%d" (List.maxBy (fun x -> -x) [ 3; 1; 2 ])
printfn "%s" (String.concat "," (List.map string (List.map2 (fun a b -> a + b) [ 1; 2 ] [ 10; 20 ])))
printfn "%s" (String.concat "," (List.map string (List.distinctBy (fun x -> x % 2) [ 1; 2; 3; 4 ])))
