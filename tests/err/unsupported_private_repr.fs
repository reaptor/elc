// expect: NOT SUPPORTED IN ELC|private
module UnsupportedPrivateRepr

type Token =
    private
    | Token of string

let create (s: string) : Token = Token s
