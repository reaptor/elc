import test from "node:test";
import assert from "node:assert/strict";
import * as $ from "../../runtime/runtime.js";

const L = $.listOfArray, A = $.listToArray;
const Some = x => ({ $: 1, _0: x });
const Ok = x => ({ $: 0, _0: x }), Err = e => ({ $: 1, _0: e });
const cur2 = f => a => b => f(a, b);

test("equals: primitives, tuples, lists, unions, records", () => {
  assert.ok($.equals(1, 1));
  assert.ok(!$.equals(1, "1"));
  assert.ok($.equals([1, "a"], [1, "a"]));
  assert.ok(!$.equals([1, 2], [1, 3]));
  assert.ok($.equals(L([1, 2, 3]), L([1, 2, 3])));
  assert.ok(!$.equals(L([1, 2]), L([1, 2, 3])));
  assert.ok($.equals(null, null));
  assert.ok(!$.equals(null, L([1])));
  assert.ok($.equals($.None, { $: 0 }));
  assert.ok(!$.equals($.None, Some(1)));
  assert.ok($.equals(Some([1, 2]), Some([1, 2])));
  assert.ok($.equals({ a: 1, b: L([1]) }, { a: 1, b: L([1]) }));
  assert.ok(!$.equals({ a: 1 }, { a: 2 }));
  assert.throws(() => $.equals(() => 1, () => 1));
});

test("equals: long lists do not overflow the stack", () => {
  const big = $.range(1, 200000);
  assert.ok($.equals(big, $.range(1, 200000)));
});

test("compare: ordering of primitives, tuples, lists, unions, records", () => {
  assert.equal($.compare(1, 2), -1);
  assert.equal($.compare("b", "a"), 1);
  assert.equal($.compare(false, true), -1);
  assert.equal($.compare([1, 2], [1, 3]), -1);
  assert.equal($.compare([2, 0], [1, 9]), 1);
  assert.equal($.compare(L([1, 2]), L([1, 2, 0])), -1);
  assert.equal($.compare(null, L([1])), -1);
  assert.equal($.compare(L([1, 3]), L([1, 2, 9])), 1);
  assert.equal($.compare($.None, Some(0)), -1);
  assert.equal($.compare(Some(2), Some(1)), 1);
  assert.equal($.compare({ a: 1, b: 2 }, { a: 1, b: 2 }), 0);
  assert.equal($.compare({ a: 1, b: 2 }, { a: 1, b: 3 }), -1);
  assert.equal($.max(3, 9), 9);
  assert.equal($.min("b", "a"), "a");
  assert.deepEqual($.max([1, 2], [1, 3]), [1, 3]);
});

test("sprintf", () => {
  assert.equal($.sprintf("hello"), "hello");
  assert.equal($.sprintf("100%%"), "100%");
  assert.equal($.sprintf("%d items")(3), "3 items");
  assert.equal($.sprintf("%s is %d years")("Ann")(30), "Ann is 30 years");
  assert.equal($.sprintf("%.2f")(3.14159), "3.14");
  assert.equal($.sprintf("%f")(1.5), "1.500000");
  assert.equal($.sprintf("%b")(true), "true");
  assert.equal($.sprintf("%c")("x"), "x");
  assert.equal($.sprintf("%x")(255), "ff");
  assert.equal($.sprintf("%X")(255), "FF");
  assert.equal($.sprintf("%x")(-1), "ffffffff");
  assert.equal($.sprintf("%5d|")(42), "   42|");
  assert.equal($.sprintf("%-5d|")(42), "42   |");
  assert.equal($.sprintf("%05d")(-42), "-0042");
  assert.equal($.sprintf("%+d")(5), "+5");
  assert.equal($.sprintf("%O")(Some(1)), "Case1 1");
  assert.equal($.sprintf("%A")(L([1, 2])), "[1; 2]");
  assert.equal($.sprintf("%A")("hi"), '"hi"');
  assert.equal($.sprintf("%d%%")(50), "50%");
  const f = $.sprintf("%d-%d");
  assert.equal(f(1)(2), "1-2");
  assert.equal(f(3)(4), "3-4"); // reusable, no shared state
  assert.equal($.sprintf("%d")(3.9), "3");
});

test("string / int / float", () => {
  assert.equal($.string(true), "True");
  assert.equal($.string(false), "False");
  assert.equal($.string(undefined), "");
  assert.equal($.string(null), "");
  assert.equal($.string(1.0), "1");
  assert.equal($.string(1.5), "1.5");
  assert.equal($.string("x"), "x");
  assert.equal($.int(3.9), 3);
  assert.equal($.int(-3.9), -3);
  assert.equal($.int("42"), 42);
  assert.equal($.int(" 7 "), 7);
  assert.throws(() => $.int("abc1"));
  assert.equal($.float("2.5"), 2.5);
  assert.equal($.float(3), 3);
  assert.throws(() => $.float("x"));
});

test("misc numeric helpers", () => {
  assert.equal($.idiv(7, 2), 3);
  assert.equal($.idiv(-7, 2), -3);
  assert.throws(() => $.idiv(1, 0));
  assert.equal($.imod(-7, 2), -1);
  assert.throws(() => $.imod(1, 0));
  assert.equal($.imul(65536, 65536), 0);
  assert.equal($.round(2.5), 2);
  assert.equal($.round(3.5), 4);
  assert.equal($.round(-2.5), -2);
  assert.equal($.round(2.4), 2);
  assert.equal($.abs(-3), 3);
  assert.equal($.fst([1, 2]), 1);
  assert.equal($.snd([1, 2]), 2);
  assert.equal($.ignore(5), undefined);
  assert.throws(() => $.failwith("boom"), /boom/);
  const e = new Error("x");
  assert.throws(() => $.raise(e), err => err === e);
  assert.equal($.c2((a, b) => a + b)(1)(2), 3);
  assert.equal($.c3((a, b, c) => a + b + c)(1)(2)(3), 6);
  assert.equal($.strConcatList(L(["a", "b"])), "ab");
  assert.deepEqual(A($.range(1, 4)), [1, 2, 3, 4]);
  assert.equal($.range(3, 1), null);
});

test("List: basics and edge cases", () => {
  const { List } = $;
  assert.equal(List.empty, null);
  assert.ok(List.isEmpty(null));
  assert.equal(List.length(L([1, 2, 3])), 3);
  assert.equal(List.head(L([1, 2])), 1);
  assert.throws(() => List.head(null));
  assert.deepEqual(A(List.tail(L([1, 2, 3]))), [2, 3]);
  assert.throws(() => List.tail(null));
  assert.deepEqual(List.tryHead(null), $.None);
  assert.deepEqual(List.tryHead(L([5])), Some(5));
  assert.equal(List.last(L([1, 2, 3])), 3);
  assert.deepEqual(List.tryLast(null), $.None);
  assert.deepEqual(List.tryLast(L([1, 9])), Some(9));
  assert.equal(List.item(1, L([5, 6, 7])), 6);
  assert.throws(() => List.item(3, L([5, 6, 7])));
  assert.throws(() => List.item(-1, L([5])));
  assert.deepEqual(List.tryItem(5, L([1])), $.None);
  assert.deepEqual(List.tryItem(0, L([1])), Some(1));
  assert.deepEqual(A(List.rev(L([1, 2, 3]))), [3, 2, 1]);
  assert.deepEqual(A(List.append(L([1]), L([2, 3]))), [1, 2, 3]);
  assert.deepEqual(A(List.append(null, L([2]))), [2]);
  assert.deepEqual(A(List.append(L([2]), null)), [2]);
  assert.deepEqual(A(List.concat(L([L([1]), null, L([2, 3])]))), [1, 2, 3]);
  assert.deepEqual(A(List.singleton(1)), [1]);
});

test("List: higher-order functions call curried callbacks", () => {
  const { List } = $;
  const xs = L([1, 2, 3, 4]);
  assert.deepEqual(A(List.map(x => x * 2, xs)), [2, 4, 6, 8]);
  assert.deepEqual(A(List.mapi(i => x => i * x, xs)), [0, 2, 6, 12]);
  const seen = [];
  List.iter(x => seen.push(x), xs);
  List.iteri(i => x => seen.push([i, x]), L([9]));
  assert.deepEqual(seen, [1, 2, 3, 4, [0, 9]]);
  assert.deepEqual(A(List.filter(x => x % 2 === 0, xs)), [2, 4]);
  assert.deepEqual(A(List.choose(x => (x > 2 ? Some(x * 10) : $.None), xs)), [30, 40]);
  assert.deepEqual(A(List.collect(x => L([x, x]), L([1, 2]))), [1, 1, 2, 2]);
  assert.equal(List.fold(s => x => s + x, 100, xs), 110);
  assert.equal(List.fold(s => x => s + String(x), "", xs), "1234"); // left-to-right
  assert.equal(List.foldBack(x => s => s + String(x), xs, ""), "4321");
  assert.equal(List.reduce(a => b => a - b, xs), -8);
  assert.throws(() => List.reduce(a => b => a, null));
  assert.ok(List.exists(x => x > 3, xs));
  assert.ok(!List.exists(x => x > 4, xs));
  assert.ok(List.forall(x => x > 0, xs));
  assert.ok(List.forall(x => false, null));
  assert.ok(List.contains(L([1]), L([L([1])])));
  assert.equal(List.find(x => x > 2, xs), 3);
  assert.throws(() => List.find(x => x > 9, xs));
  assert.deepEqual(List.tryFind(x => x > 9, xs), $.None);
  assert.deepEqual(List.tryFindIndex(x => x === 3, xs), Some(2));
  assert.deepEqual(List.tryPick(x => (x > 1 ? Some(x + 1) : $.None), xs), Some(3));
  const [yes, no] = List.partition(x => x < 3, xs);
  assert.deepEqual([A(yes), A(no)], [[1, 2], [3, 4]]);
});

test("List: zip/unzip/init/take/skip/sum/min/max", () => {
  const { List } = $;
  const z = List.zip(L([1, 2]), L(["a", "b"]));
  assert.deepEqual(A(z), [[1, "a"], [2, "b"]]);
  assert.throws(() => List.zip(L([1]), L([1, 2])));
  const [a, b] = List.unzip(z);
  assert.deepEqual([A(a), A(b)], [[1, 2], ["a", "b"]]);
  assert.deepEqual(A(List.init(3, i => i * i)), [0, 1, 4]);
  assert.equal(List.init(0, i => i), null);
  assert.deepEqual(A(List.replicate(2, "x")), ["x", "x"]);
  assert.deepEqual(A(List.take(2, L([1, 2, 3]))), [1, 2]);
  assert.throws(() => List.take(4, L([1, 2, 3])));
  assert.deepEqual(A(List.truncate(10, L([1, 2]))), [1, 2]);
  assert.deepEqual(A(List.skip(1, L([1, 2, 3]))), [2, 3]);
  assert.throws(() => List.skip(4, L([1, 2, 3])));
  assert.equal(List.sum(L([1, 2, 3])), 6);
  assert.equal(List.sum(null), 0);
  assert.equal(List.sumBy(x => x * 2, L([1, 2])), 6);
  assert.equal(List.max(L([3, 9, 2])), 9);
  assert.equal(List.min(L(["b", "a"])), "a");
  assert.throws(() => List.max(null));
  assert.throws(() => List.min(null));
  assert.deepEqual(A(List.indexed(L(["a", "b"]))), [[0, "a"], [1, "b"]]);
  assert.deepEqual(A(List.pairwise(L([1, 2, 3]))), [[1, 2], [2, 3]]);
  assert.equal(List.pairwise(L([1])), null);
});

test("List: sorting is structural and stable", () => {
  const { List } = $;
  assert.deepEqual(A(List.sort(L([3, 1, 2]))), [1, 2, 3]);
  assert.deepEqual(A(List.sort(L(["b", "a", "c"]))), ["a", "b", "c"]);
  assert.deepEqual(A(List.sort(L([[2, "a"], [1, "z"], [1, "b"]]))), [[1, "b"], [1, "z"], [2, "a"]]);
  assert.deepEqual(A(List.sortDescending(L([1, 3, 2]))), [3, 2, 1]);
  const items = L([[1, "a"], [0, "b"], [1, "c"], [0, "d"]]);
  assert.deepEqual(A(List.sortBy(p => p[0], items)).map(p => p[1]), ["b", "d", "a", "c"]);
  assert.deepEqual(A(List.sortWith(a => b => b[0] - a[0], items)).map(p => p[1]), ["a", "c", "b", "d"]);
  const orig = L([2, 1]);
  List.sort(orig);
  assert.deepEqual(A(orig), [2, 1]); // input untouched
});

test("List: distinct / groupBy / except", () => {
  const { List } = $;
  assert.deepEqual(A(List.distinct(L([1, 2, 1, 3, 2]))), [1, 2, 3]);
  assert.deepEqual(A(List.distinct(L([[1], [1], [2]]))), [[1], [2]]);
  assert.deepEqual(A(List.distinct(L(["1", 1]))), ["1", 1]);
  const g = List.groupBy(x => x % 3, L([3, 1, 4, 2, 6, 7]));
  assert.deepEqual(A(g).map(([k, v]) => [k, A(v)]), [[0, [3, 6]], [1, [1, 4, 7]], [2, [2]]]); // first-occurrence key order
  const g2 = List.groupBy(x => [x.length], L(["a", "bb", "c"]));
  assert.deepEqual(A(g2).map(([k, v]) => [k, A(v)]), [[[1], ["a", "c"]], [[2], ["bb"]]]);
  assert.deepEqual(A(List.except(L([2]), L([1, 2, 3, 1]))), [1, 3]);
});

test("List: ofArray/toArray round trip", () => {
  assert.deepEqual($.List.toArray($.List.ofArray([1, 2])), [1, 2]);
  assert.equal($.List.ofArray([]), null);
  assert.deepEqual($.cons(1, null), { h: 1, t: null });
});

test("Array module", () => {
  const { Array: Arr } = $;
  assert.deepEqual(Arr.empty, []);
  assert.equal(Arr.length([1, 2]), 2);
  assert.ok(Arr.isEmpty([]));
  assert.deepEqual(Arr.map(x => x + 1, [1, 2]), [2, 3]);
  assert.deepEqual(Arr.mapi(i => x => i + x, [5, 5]), [5, 6]);
  assert.deepEqual(Arr.filter(x => x > 1, [1, 2, 3]), [2, 3]);
  assert.deepEqual(Arr.choose(x => (x > 1 ? Some(x) : $.None), [1, 2]), [2]);
  assert.equal(Arr.fold(s => x => s + x, 0, [1, 2, 3]), 6);
  assert.ok(Arr.exists(x => x === 2, [1, 2]));
  assert.ok(Arr.forall(x => x > 0, []));
  assert.deepEqual(Arr.tryFind(x => x > 5, [1]), $.None);
  assert.deepEqual(Arr.rev([1, 2, 3]), [3, 2, 1]);
  const a = [3, 1];
  assert.deepEqual(Arr.rev(a), [1, 3]);
  assert.deepEqual(a, [3, 1]);
  assert.deepEqual(Arr.append([1], [2]), [1, 2]);
  assert.deepEqual(Arr.concat([[1], [2, 3]]), [1, 2, 3]);
  assert.deepEqual(Arr.init(3, i => i), [0, 1, 2]);
  assert.deepEqual(Arr.create(2, "a"), ["a", "a"]);
  assert.deepEqual(A(Arr.toList([1, 2])), [1, 2]);
  assert.deepEqual(Arr.ofList(L([1, 2])), [1, 2]);
  assert.equal(Arr.sum([1, 2]), 3);
  assert.deepEqual(Arr.sort([3, 1, 2]), [1, 2, 3]);
  assert.deepEqual(Arr.sortBy(x => -x, [1, 3, 2]), [3, 2, 1]);
  assert.deepEqual(Arr.zip([1], ["a"]), [[1, "a"]]);
  assert.deepEqual(Arr.take(1, [1, 2]), [1]);
  assert.deepEqual(Arr.skip(1, [1, 2]), [2]);
  const log = [];
  Arr.iter(x => log.push(x), [1]);
  Arr.iteri(i => x => log.push(i + x), [5]);
  assert.deepEqual(log, [1, 5]);
});

test("Option and Result modules", () => {
  const { Option, Result } = $;
  assert.ok(Option.isSome(Some(1)));
  assert.ok(Option.isNone($.None));
  assert.deepEqual(Option.map(x => x + 1, Some(1)), Some(2));
  assert.deepEqual(Option.map(x => x + 1, $.None), $.None);
  assert.deepEqual(Option.bind(x => Some(x * 2), Some(2)), Some(4));
  assert.deepEqual(Option.bind(x => Some(x * 2), $.None), $.None);
  assert.equal(Option.defaultValue(0, $.None), 0);
  assert.equal(Option.defaultValue(0, Some(5)), 5);
  assert.equal(Option.defaultWith(u => { assert.equal(u, undefined); return 7; }, $.None), 7);
  assert.deepEqual(Option.orElse(Some(9), $.None), Some(9));
  assert.deepEqual(Option.orElse(Some(9), Some(1)), Some(1));
  const log = [];
  Option.iter(x => log.push(x), Some(1));
  Option.iter(x => log.push(x), $.None);
  assert.deepEqual(log, [1]);
  assert.deepEqual(Option.filter(x => x > 1, Some(1)), $.None);
  assert.deepEqual(Option.filter(x => x > 1, Some(2)), Some(2));
  assert.deepEqual(A(Option.toList(Some(1))), [1]);
  assert.equal(Option.toList($.None), null);
  assert.ok(Option.exists(x => x === 1, Some(1)));
  assert.ok(!Option.exists(x => true, $.None));
  assert.equal(Option.get(Some(3)), 3);
  assert.throws(() => Option.get($.None));

  assert.deepEqual(Result.map(x => x + 1, Ok(1)), Ok(2));
  assert.deepEqual(Result.map(x => x + 1, Err("e")), Err("e"));
  assert.deepEqual(Result.mapError(e => e + "!", Err("e")), Err("e!"));
  assert.deepEqual(Result.mapError(e => e + "!", Ok(1)), Ok(1));
  assert.deepEqual(Result.bind(x => Err("no"), Ok(1)), Err("no"));
  assert.deepEqual(Result.bind(x => Ok(x), Err("a")), Err("a"));
  assert.equal(Result.defaultValue(0, Err("x")), 0);
  assert.equal(Result.defaultValue(0, Ok(4)), 4);
  assert.ok(Result.isOk(Ok(1)));
  assert.ok(Result.isError(Err(1)));
});

test("String module", () => {
  const S = $.String;
  assert.equal(S.length("abc"), 3);
  assert.equal(S.concat(", ", L(["a", "b", "c"])), "a, b, c");
  assert.equal(S.concat(",", null), "");
  assert.equal(S.replicate(3, "ab"), "ababab");
  assert.equal(S.replicate(0, "ab"), "");
  assert.ok(S.forall(c => c >= "0" && c <= "9", "123"));
  assert.ok(S.forall(c => false, ""));
  assert.ok(S.exists(c => c === "b", "abc"));
  assert.ok(!S.exists(c => true, ""));
  assert.equal(S.map(c => c.toUpperCase(), "abc"), "ABC");
  assert.equal(S.filter(c => c !== "a", "banana"), "bnn");
});

test("Async / Promise helpers", async () => {
  const { Async, Promise: P } = $;
  assert.equal(await Async.StartAsPromise($.asyncCold(() => Promise.resolve(5))), 5);
  const t0 = Date.now();
  await Async.StartAsPromise(Async.Sleep(20));
  assert.ok(Date.now() - t0 >= 15);
  assert.equal(await Async.StartAsPromise(Async.AwaitPromise(Promise.resolve("x"))), "x");
  assert.deepEqual(await Async.StartAsPromise(Async.Parallel(L([Async.Return(1), Async.Return(2)]))), [1, 2]);
  assert.equal(await Async.StartAsPromise(Async.Ignore(Async.Return(3))), undefined);
  // cold: nothing runs until started
  let ran = 0;
  const cold = $.asyncCold(async () => { ran++; return 1; });
  assert.equal(ran, 0);
  Async.StartImmediate(cold);
  assert.equal(ran, 1);
  await cold();
  assert.equal(ran, 2);

  assert.equal(await P.create(res => rej => res(1)), 1);
  await assert.rejects(P.create(res => rej => rej(new Error("no"))), /no/);
  assert.equal(await P.map(x => x + 1, P.resolve(1)), 2);
  assert.equal(await P.bind(x => P.resolve(x * 2), P.resolve(4)), 8);
  assert.equal(await P.catch(e => "caught", P.reject(new Error("x"))), "caught");
  await assert.rejects(P.reject(new Error("r")), /r/);
});

test("JS interop helpers: createObj, uncurry, option erasure, importCss", async () => {
  const { installDom } = await import("./fakedom.mjs");
  assert.deepEqual($.JsInterop.createObj($.listOfArray([["a", 1], ["b", "x"], ["a", 2]])), { a: 2, b: "x" });
  assert.equal($.u2(a => b => a - b)(5, 3), 2);
  assert.equal($.u3(a => b => c => a + b + c)(1, 2, 3), 6);
  assert.equal($.optErase($.some(0)), 0);
  assert.equal($.optErase($.None), undefined);
  const doc = installDom();
  doc.head = doc.createElement("head");
  doc.querySelectorAll = () => doc.head.childNodes;
  $.importCss("/styles/app.css");
  $.importCss("/styles/app.css");
  assert.equal(doc.head.childNodes.length, 1);
  assert.equal(doc.head.childNodes[0].getAttribute("href"), "/styles/app.css");
});
