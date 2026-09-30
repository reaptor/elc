module AsyncTest

open Fable.Core

let delay (ms: int) (x: int) : Async<int> =
    async {
        do! Async.Sleep ms
        return x
    }

let sumAll : Async<int> =
    async {
        let! a = delay 20 1
        let! b = delay 10 2
        let c = a + b
        return c * 10
    }

let safeDiv (a: int) (b: int) : Async<Result<int, string>> =
    async {
        try
            if b = 0 then failwith "div by zero"
            return Ok(a / b)
        with ex ->
            return Error ex.Message
    }

let describe (r: Result<int, string>) : string =
    match r with
    | Ok v -> "ok " + string v
    | Error e -> "error " + e

let loop (n: int) : Async<int> =
    async {
        for i in [ 1 .. n ] do
            let! v = delay 1 i
            printfn "step %d" v
        return n
    }

let viaPromise : JS.Promise<string> =
    promise {
        let! x = Promise.lift 5
        let! y = Promise.map (fun v -> v * 2) (Promise.lift 4)
        return "promise " + string (x + y)
    }

let viaTask : System.Threading.Tasks.Task<int> =
    task {
        let! inner = task { return 20 }
        return inner + 1
    }

printfn "start"
Async.StartImmediate(
    async {
        let! v = sumAll
        printfn "sum %d" v
        let! r1 = safeDiv 10 2
        printfn "%s" (describe r1)
        let! r2 = safeDiv 1 0
        printfn "%s" (describe r2)
        let! n = loop 3
        printfn "looped %d" n
        let! s = Async.AwaitPromise viaPromise
        printfn "%s" s
        printfn "done"
    }
)
printfn "after start"
