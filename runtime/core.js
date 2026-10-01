// elc runtime core: value helpers, structural equality/comparison, sprintf, FSharp.Core subset, Async/Promise.
// Representation contract: see docs/REPR.md. Internal objects are named X_ so the JS globals stay usable here.

// ---------------------------------------------------------------- currying / basic helpers
export const exnMessage = e => (e && e.message !== undefined ? e.message : String(e));
export const compose = (f, g) => x => g(f(x));
export function matchFail() { return new Error("Incomplete pattern match"); }
export const c2 = f => a => b => f(a, b);
export const c3 = f => a => b => c => f(a, b, c);
export const c4 = f => a => b => c => d => f(a, b, c, d);
export const c5 = f => a => b => c => d => e => f(a, b, c, d, e);

// uncurry: F# function values are curried; JS callbacks (props of imported React components) take n arguments
export const u2 = f => (a, b) => f(a)(b);
export const u3 = f => (a, b, c) => f(a)(b)(c);
export const u4 = f => (a, b, c, d) => f(a)(b)(c)(d);
export const u5 = f => (a, b, c, d, e) => f(a)(b)(c)(d)(e);

export const None = Object.freeze({ $: 0 });
export const some = x => ({ $: 1, _0: x });
const isSome = o => o.$ === 1;

export const cons = (h, t) => ({ h, t });
export function listToArray(xs) { const r = []; for (; xs != null; xs = xs.t) r.push(xs.h); return r; }
export function listOfArray(a, tail = null) { let l = tail; for (let i = a.length - 1; i >= 0; i--) l = { h: a[i], t: l }; return l; }
export function range(a, b) { let l = null; for (let i = b; i >= a; i--) l = { h: i, t: l }; return l; }
const toA = listToArray, fromA = listOfArray;

export const imul = Math.imul;
export function idiv(a, b) { if (b === 0) throw new Error("Attempted to divide by zero."); return (a / b) | 0; }
export function imod(a, b) { if (b === 0) throw new Error("Attempted to divide by zero."); return (a % b) | 0; }
export function failwith(msg) { throw new Error(msg); }
export function raise(e) { throw e; }
export const id = x => x;
export const not = b => !b;
export const fst = t => t[0];
export const snd = t => t[1];
export const ignore = () => undefined;
export const box = x => x;
export const unbox = x => x;
export const abs = Math.abs;
export const floor = Math.floor;
export const ceil = Math.ceil;
export const sqrt = Math.sqrt;
export function round(x) { return Math.abs(x % 1) === 0.5 ? 2 * Math.round(x / 2) : Math.round(x); } // banker's rounding
export const max = (a, b) => (compare(a, b) < 0 ? b : a);
export const min = (a, b) => (compare(a, b) < 0 ? a : b);

// ---------------------------------------------------------------- structural equality / comparison
const isCons = a => a.$ === undefined && "h" in a && "t" in a;

export function equals(a, b) {
  if (a === b) return true;
  const ta = typeof a;
  if (ta === "function" || typeof b === "function") throw new Error("Cannot compare functions for equality.");
  if (ta !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!equals(a[i], b[i])) return false;
    return true;
  }
  if (isCons(a)) { // iterate along the spine to avoid deep recursion
    if (!isCons(b)) return false;
    while (a !== null && b !== null) {
      if (!equals(a.h, b.h)) return false;
      a = a.t; b = b.t;
    }
    return a === b;
  }
  if (a.$ !== b.$) return false;
  const ka = Object.keys(a);
  if (ka.length !== Object.keys(b).length) return false;
  for (const k of ka) if (!(k in b) || !equals(a[k], b[k])) return false;
  return true;
}

const sign = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
export function compare(a, b) {
  if (a === b) return 0;
  const ta = typeof a;
  if (ta === "function" || typeof b === "function") throw new Error("Cannot compare functions.");
  if (ta !== "object" || typeof b !== "object") return sign(a, b);
  if (a === null) return -1; // empty list sorts first
  if (b === null) return 1;
  if (Array.isArray(a)) {
    if (a.length !== b.length) return a.length < b.length ? -1 : 1;
    for (let i = 0; i < a.length; i++) { const c = compare(a[i], b[i]); if (c !== 0) return c; }
    return 0;
  }
  if (isCons(a)) {
    while (a !== null && b !== null) {
      const c = compare(a.h, b.h);
      if (c !== 0) return c;
      a = a.t; b = b.t;
    }
    return a === b ? 0 : a === null ? -1 : 1;
  }
  if (a.$ !== b.$) return sign(a.$, b.$);
  for (const k of Object.keys(a)) {
    if (k === "$") continue;
    const c = compare(a[k], b[k]);
    if (c !== 0) return c;
  }
  return 0;
}

// hash-backed set/dictionary: primitives via Map, everything else via linear structural scan
const isPrim = x => x == null || (typeof x !== "object" && typeof x !== "function");
function mkDict() {
  const prim = new Map(), other = [], entries = [];
  const find = k => {
    if (isPrim(k)) return prim.get(k);
    for (const e of other) if (equals(e.k, k)) return e;
  };
  return {
    entries,
    get: find,
    add(k, v) { const e = { k, v }; (isPrim(k) ? prim.set(k, e) : other.push(e)); entries.push(e); return e; },
  };
}

// ---------------------------------------------------------------- string / show / sprintf
export function show(x, nested) {
  if (x === undefined) return "()";
  if (x === null) return "[]";
  switch (typeof x) {
    case "string": return nested ? JSON.stringify(x) : x;
    case "number": return String(x);
    case "boolean": return String(x);
    case "function": return "<fun>";
  }
  if (Array.isArray(x)) return "[|" + x.map(e => show(e, true)).join("; ") + "|]";
  if (isCons(x)) return "[" + toA(x).map(e => show(e, true)).join("; ") + "]";
  if (x.$ !== undefined) {
    const args = Object.keys(x).filter(k => k !== "$").map(k => show(x[k], true));
    return "Case" + x.$ + (args.length ? (args.length === 1 ? " " + args[0] : "(" + args.join(", ") + ")") : "");
  }
  const ks = Object.keys(x);
  return ks.length ? "{ " + ks.map(k => k + " = " + show(x[k], true)).join("; ") + " }" : "{ }";
}

export function string(x) {
  if (x === undefined || x === null) return "";
  if (typeof x === "boolean") return x ? "True" : "False";
  if (typeof x === "string") return x;
  if (typeof x === "number") return String(x);
  return show(x);
}

export function int(x) {
  if (typeof x === "string") {
    if (x.length === 1 && !(x >= "0" && x <= "9")) return x.charCodeAt(0); // char -> code
    const t = x.trim(), n = t === "" ? NaN : Number(t);
    if (!Number.isFinite(n)) throw new Error(`The input string '${x}' was not in a correct format.`);
    return Math.trunc(n) | 0;
  }
  if (typeof x === "boolean") return x ? 1 : 0;
  return Math.trunc(x) | 0;
}

export function char(x) { return typeof x === "number" ? String.fromCharCode(x) : x; }
export const charCode = c => c.charCodeAt(0);
export function float(x) {
  if (typeof x === "string") {
    const t = x.trim(), n = t === "" ? NaN : Number(t);
    if (Number.isNaN(n) && t !== "NaN") throw new Error(`The input string '${x}' was not in a correct format.`);
    return n;
  }
  if (typeof x === "boolean") return x ? 1 : 0;
  return Number(x);
}

const FMT = /%([-+0 #]*)(\d+)?(?:\.(\d+))?([a-zA-Z%])/g;
function fmtOne(flags, width, prec, type, a) {
  let s, numeric = true;
  switch (type) {
    case "d": case "i": case "u": s = String(Math.trunc(a)); break;
    case "f": case "F": s = Number(a).toFixed(prec ?? 6); break;
    case "e": case "E":
      s = Number(a).toExponential(prec ?? 6).replace(/e([+-])(\d+)/, (_, sg, d) => "e" + sg + d.padStart(3, "0"));
      if (type === "E") s = s.toUpperCase();
      break;
    case "g": case "G": s = String(a); break;
    case "x": s = (a < 0 ? a >>> 0 : a).toString(16); break;
    case "X": s = (a < 0 ? a >>> 0 : a).toString(16).toUpperCase(); break;
    case "o": s = (a < 0 ? a >>> 0 : a).toString(8); break;
    case "s": s = string(a); numeric = false; break;
    case "b": s = a ? "true" : "false"; numeric = false; break;
    case "c": s = String(a); numeric = false; break;
    case "O": s = string(a); numeric = false; break;
    case "A": s = show(a, true); numeric = false; break;
    default: throw new Error(`Unsupported format specifier %${type}`);
  }
  if (numeric && !s.startsWith("-")) { if (flags.includes("+")) s = "+" + s; else if (flags.includes(" ")) s = " " + s; }
  if (width !== undefined && s.length < width) {
    if (flags.includes("-")) s = s.padEnd(width);
    else if (flags.includes("0") && numeric) {
      const m = /^[-+ ]/.exec(s), sg = m ? m[0] : "";
      s = sg + s.slice(sg.length).padStart(width - sg.length, "0");
    } else s = s.padStart(width);
  }
  return s;
}

export function sprintf(fmt) {
  const lits = [], specs = [];
  let last = 0, m;
  FMT.lastIndex = 0;
  let lit = "";
  while ((m = FMT.exec(fmt))) {
    lit += fmt.slice(last, m.index);
    last = FMT.lastIndex;
    if (m[4] === "%") { lit += "%"; continue; }
    lits.push(lit); lit = "";
    specs.push([m[1], m[2] === undefined ? undefined : +m[2], m[3] === undefined ? undefined : +m[3], m[4]]);
  }
  lits.push(lit + fmt.slice(last));
  const n = specs.length;
  if (n === 0) return lits[0];
  const step = (i, acc) => a => {
    const s = acc + fmtOne(...specs[i], a) + lits[i + 1];
    return i + 1 === n ? s : step(i + 1, s);
  };
  return step(0, lits[0]);
}

function kformat(fmt, k) {
  const f = sprintf(fmt);
  if (typeof f === "string") return k(f);
  const wrap = g => (typeof g === "function" ? a => wrap(g(a)) : k(g));
  return wrap(f);
}
export const printfn = fmt => kformat(fmt, s => { console.log(s); });
export const failwithf = fmt => kformat(fmt, s => { throw new Error(s); });

export function strConcatList(xs) { return (Array.isArray(xs) ? xs : toA(xs)).join(""); }

// ---------------------------------------------------------------- array-level implementations (shared by List and Array)
const empty = () => new Error("The input list was empty.");
const oob = () => new Error("The index was outside the range of elements in the collection.");
const notFound = () => new Error("An index satisfying the predicate was not found in the collection.");
const checkCount = (n, len) => { if (n < 0 || n > len) throw new Error("The input must be non-negative and not exceed the collection length."); };
const cmpBy = f => (a, b) => f(a)(b);

const A = {
  map: (f, xs) => xs.map(x => f(x)),
  mapi: (f, xs) => xs.map((x, i) => f(i)(x)),
  iter: (f, xs) => { for (const x of xs) f(x); },
  iteri: (f, xs) => { xs.forEach((x, i) => f(i)(x)); },
  filter: (f, xs) => xs.filter(x => f(x)),
  choose: (f, xs) => { const r = []; for (const x of xs) { const o = f(x); if (isSome(o)) r.push(o._0); } return r; },
  fold: (f, s, xs) => { for (const x of xs) s = f(s)(x); return s; },
  foldBack: (f, xs, s) => { for (let i = xs.length - 1; i >= 0; i--) s = f(xs[i])(s); return s; },
  reduce: (f, xs) => { if (!xs.length) throw empty(); let s = xs[0]; for (let i = 1; i < xs.length; i++) s = f(s)(xs[i]); return s; },
  exists: (f, xs) => xs.some(x => f(x)),
  forall: (f, xs) => xs.every(x => f(x)),
  contains: (x, xs) => xs.some(y => equals(x, y)),
  tryFindIndex: (f, xs) => { const i = xs.findIndex(x => f(x)); return i < 0 ? None : some(i); },
  tryFind: (f, xs) => { for (const x of xs) if (f(x)) return some(x); return None; },
  find: (f, xs) => { for (const x of xs) if (f(x)) return x; throw notFound(); },
  tryPick: (f, xs) => { for (const x of xs) { const o = f(x); if (isSome(o)) return o; } return None; },
  rev: xs => xs.slice().reverse(),
  append: (a, b) => a.concat(b),
  init: (n, f) => { const r = new Array(n); for (let i = 0; i < n; i++) r[i] = f(i); return r; },
  replicate: (n, x) => new Array(n).fill(x),
  take: (n, xs) => { checkCount(n, xs.length); return xs.slice(0, n); },
  skip: (n, xs) => { checkCount(n, xs.length); return xs.slice(n); },
  truncate: (n, xs) => xs.slice(0, Math.max(0, n)),
  sum: xs => { let s = 0; for (const x of xs) s += x; return s; },
  sumBy: (f, xs) => { let s = 0; for (const x of xs) s += f(x); return s; },
  max: xs => { if (!xs.length) throw empty(); return xs.reduce((a, b) => (compare(a, b) < 0 ? b : a)); },
  min: xs => { if (!xs.length) throw empty(); return xs.reduce((a, b) => (compare(a, b) <= 0 ? a : b)); },
  sort: xs => xs.slice().sort(compare), // Array.prototype.sort is stable
  sortDescending: xs => xs.slice().sort((a, b) => compare(b, a)),
  sortWith: (f, xs) => xs.slice().sort(cmpBy(f)),
  sortBy: (f, xs) => xs.map(x => [f(x), x]).sort((a, b) => compare(a[0], b[0])).map(p => p[1]),
  zip: (a, b) => {
    if (a.length !== b.length) throw new Error("The arrays have different lengths.");
    return a.map((x, i) => [x, b[i]]);
  },
  indexed: xs => xs.map((x, i) => [i, x]),
  pairwise: xs => xs.slice(1).map((x, i) => [xs[i], x]),
  distinct: xs => { const d = mkDict(); for (const x of xs) if (!d.get(x)) d.add(x, true); return d.entries.map(e => e.k); },
  except: (ex, xs) => { const d = mkDict(); for (const x of ex) if (!d.get(x)) d.add(x, true); const r = []; for (const x of xs) if (!d.get(x)) { d.add(x, true); r.push(x); } return r; },
  groupBy: (f, xs) => {
    const d = mkDict();
    for (const x of xs) { const k = f(x), e = d.get(k) || d.add(k, []); e.v.push(x); }
    return d.entries.map(e => [e.k, e.v]);
  },
};

// Lift an array-level function to lists: the last argument (the list) is converted, results optionally converted back.
const viaArr = (fn, back) => (...a) => {
  a[a.length - 1] = toA(a[a.length - 1]);
  const r = fn(...a);
  return back ? back(r) : r;
};
const lift = (names, back) => Object.fromEntries(names.map(n => [n, viaArr(A[n], back)]));

// ---------------------------------------------------------------- List
const List_ = {
  empty: null,
  ...lift(["map", "mapi", "filter", "choose", "rev", "take", "skip", "truncate", "sort", "sortBy", "sortDescending", "sortWith",
    "distinct", "indexed", "pairwise"], fromA),
  ...lift(["iter", "iteri", "fold", "reduce", "exists", "forall", "contains", "find", "tryFind", "tryFindIndex", "tryPick",
    "sum", "sumBy", "max", "min"]),
  isEmpty: xs => xs == null,
  map2: (f, xs, ys) => { const a = toA(xs), b = toA(ys); if (a.length !== b.length) throw new Error("The lists had different lengths."); return fromA(a.map((x, i) => f(x)(b[i]))); },
  maxBy: (f, xs) => { const a = toA(xs); if (!a.length) throw empty(); let best = a[0], bk = f(best); for (const x of a.slice(1)) { const k = f(x); if (compare(k, bk) > 0) { best = x; bk = k; } } return best; },
  minBy: (f, xs) => { const a = toA(xs); if (!a.length) throw empty(); let best = a[0], bk = f(best); for (const x of a.slice(1)) { const k = f(x); if (compare(k, bk) < 0) { best = x; bk = k; } } return best; },
  sortByDescending: (f, xs) => fromA(toA(xs).map((x, i) => [f(x), i, x]).sort((p, q) => compare(q[0], p[0]) || p[1] - q[1]).map(p => p[2])),
  distinctBy: (f, xs) => { const seen = []; const out = []; for (const x of toA(xs)) { const k = f(x); if (!seen.some(y => equals(y, k))) { seen.push(k); out.push(x); } } return fromA(out); },
  splitAt: (n, xs) => { const a = toA(xs); checkCount(n, a.length); return [fromA(a.slice(0, n)), fromA(a.slice(n))]; },
  findIndex: (f, xs) => { const i = toA(xs).findIndex(x => f(x)); if (i < 0) throw notFound(); return i; },
  average: xs => { const a = toA(xs); if (!a.length) throw empty(); return a.reduce((p, q) => p + q, 0) / a.length; },
  foldBack: (f, xs, s) => A.foldBack(f, toA(xs), s),
  length: xs => { let n = 0; for (; xs != null; xs = xs.t) n++; return n; },
  head: xs => { if (xs == null) throw empty(); return xs.h; },
  tail: xs => { if (xs == null) throw empty(); return xs.t; },
  tryHead: xs => (xs == null ? None : some(xs.h)),
  last: xs => { if (xs == null) throw empty(); while (xs.t != null) xs = xs.t; return xs.h; },
  tryLast: xs => { if (xs == null) return None; while (xs.t != null) xs = xs.t; return some(xs.h); },
  item: (i, xs) => { if (i < 0) throw oob(); for (; xs != null; xs = xs.t, i--) if (i === 0) return xs.h; throw oob(); },
  tryItem: (i, xs) => { if (i < 0) return None; for (; xs != null; xs = xs.t, i--) if (i === 0) return some(xs.h); return None; },
  append: (a, b) => (b == null ? a : fromA(toA(a), b)),
  concat: xss => fromA([].concat(...toA(xss).map(toA))),
  collect: (f, xs) => fromA([].concat(...toA(xs).map(x => toA(f(x))))),
  partition: (f, xs) => { const y = [], n = []; for (const x of toA(xs)) (f(x) ? y : n).push(x); return [fromA(y), fromA(n)]; },
  zip: (a, b) => fromA(A.zip(toA(a), toA(b))),
  unzip: xs => { const a = toA(xs); return [fromA(a.map(p => p[0])), fromA(a.map(p => p[1]))]; },
  init: (n, f) => fromA(A.init(n, f)),
  replicate: (n, x) => fromA(A.replicate(n, x)),
  except: (ex, xs) => fromA(A.except(toA(ex), toA(xs))),
  groupBy: (f, xs) => fromA(A.groupBy(f, toA(xs)).map(([k, v]) => [k, fromA(v)])),
  ofArray: xs => fromA(xs),
  toArray: xs => toA(xs),
  singleton: x => ({ h: x, t: null }),
};

// ---------------------------------------------------------------- Array
const Array_ = {
  empty: [],
  ...Object.fromEntries(["map", "mapi", "iter", "iteri", "filter", "choose", "fold", "exists", "forall", "tryFind", "rev", "append",
    "init", "sum", "sort", "sortBy", "zip", "take", "skip"].map(n => [n, A[n]])),
  length: xs => xs.length,
  isEmpty: xs => xs.length === 0,
  concat: xss => [].concat(...xss),
  create: (n, x) => A.replicate(n, x),
  ofList: xs => toA(xs),
  toList: xs => fromA(xs),
};

// ---------------------------------------------------------------- Option / Result
const Option_ = {
  isSome, isNone: o => o.$ === 0,
  map: (f, o) => (isSome(o) ? some(f(o._0)) : o),
  bind: (f, o) => (isSome(o) ? f(o._0) : o),
  defaultValue: (d, o) => (isSome(o) ? o._0 : d),
  defaultWith: (f, o) => (isSome(o) ? o._0 : f(undefined)),
  orElse: (alt, o) => (isSome(o) ? o : alt),
  iter: (f, o) => { if (isSome(o)) f(o._0); },
  filter: (f, o) => (isSome(o) && f(o._0) ? o : None),
  toList: o => (isSome(o) ? { h: o._0, t: null } : null),
  exists: (f, o) => isSome(o) && !!f(o._0),
  get: o => { if (!isSome(o)) throw new Error("The option value was None"); return o._0; },
};

const isOk = r => r.$ === 0;
const Result_ = {
  map: (f, r) => (isOk(r) ? { $: 0, _0: f(r._0) } : r),
  mapError: (f, r) => (isOk(r) ? r : { $: 1, _0: f(r._0) }),
  bind: (f, r) => (isOk(r) ? f(r._0) : r),
  defaultValue: (d, r) => (isOk(r) ? r._0 : d),
  isOk,
  isError: r => r.$ === 1,
};

// ---------------------------------------------------------------- String (char = string of length 1)
const chars = s => s.split(""); // UTF-16 units, like .NET chars
const String_ = {
  length: s => s.length,
  concat: (sep, xs) => (Array.isArray(xs) ? xs : toA(xs)).join(sep),
  replicate: (n, s) => { if (n < 0) throw new Error("The input must be non-negative."); return s.repeat(n); },
  forall: (f, s) => chars(s).every(c => f(c)),
  exists: (f, s) => chars(s).some(c => f(c)),
  map: (f, s) => chars(s).map(c => f(c)).join(""),
  filter: (f, s) => chars(s).filter(c => f(c)).join(""),
};

// ---------------------------------------------------------------- Async / Promise (Async<'T> = () => Promise<'T>)
const logErr = e => { console.error(e); };
export const asyncCold = fn => () => fn();

const Async_ = {
  Sleep: ms => () => new Promise(r => setTimeout(() => r(undefined), ms)),
  StartImmediate: a => { a().catch(logErr); },
  Start: a => { a().catch(logErr); },
  StartAsPromise: a => a(),
  AwaitPromise: p => () => p,
  AwaitTask: p => () => p,
  Parallel: xs => () => Promise.all(toA(xs).map(a => a())),
  Ignore: a => () => a().then(() => undefined),
  Return: x => () => Promise.resolve(x),
};

const Promise_ = {
  create: f => new Promise((res, rej) => { f(res)(rej); }),
  resolve: x => Promise.resolve(x),
  reject: e => Promise.reject(e),
  map: (f, p) => p.then(x => f(x)),
  bind: (f, p) => p.then(x => f(x)),
  catch: (f, p) => p.catch(e => f(e)),
  iter: (f, p) => { p.then(x => f(x)).catch(logErr); },
  all: ps => Promise.all(toA(ps)),
  lift: x => Promise.resolve(x),
  sleep: ms => new Promise(r => setTimeout(() => r(undefined), ms)),
  start: p => { p.catch(logErr); },
};

// ---------------------------------------------------------------- Map / Set (immutable sorted arrays)
function lowerBound(arr, key, keyOf) {
  let lo = 0, hi = arr.length;
  while (lo < hi) { const mid = (lo + hi) >> 1; if (compare(keyOf(arr[mid]), key) < 0) lo = mid + 1; else hi = mid; }
  return lo;
}
const mk = e => ({ e });
const mkey = x => x[0];
const Map_ = {
  empty: mk([]),
  add: (k, v, m) => {
    const i = lowerBound(m.e, k, mkey), e = m.e.slice();
    if (i < e.length && compare(e[i][0], k) === 0) e[i] = [k, v]; else e.splice(i, 0, [k, v]);
    return mk(e);
  },
  remove: (k, m) => {
    const i = lowerBound(m.e, k, mkey);
    if (i < m.e.length && compare(m.e[i][0], k) === 0) { const e = m.e.slice(); e.splice(i, 1); return mk(e); }
    return m;
  },
  tryFind: (k, m) => { const i = lowerBound(m.e, k, mkey); return i < m.e.length && compare(m.e[i][0], k) === 0 ? { $: 1, _0: m.e[i][1] } : None; },
  find: (k, m) => { const i = lowerBound(m.e, k, mkey); if (i < m.e.length && compare(m.e[i][0], k) === 0) return m.e[i][1]; throw new Error("The given key was not present in the dictionary."); },
  containsKey: (k, m) => { const i = lowerBound(m.e, k, mkey); return i < m.e.length && compare(m.e[i][0], k) === 0; },
  count: m => m.e.length,
  isEmpty: m => m.e.length === 0,
  toList: m => fromA(m.e.map(([k, v]) => [k, v])),
  ofList: xs => toA(xs).reduce((m, [k, v]) => Map_.add(k, v, m), Map_.empty),
  map: (f, m) => mk(m.e.map(([k, v]) => [k, f(k)(v)])),
  filter: (f, m) => mk(m.e.filter(([k, v]) => f(k)(v))),
  fold: (f, s, m) => m.e.reduce((acc, [k, v]) => f(acc)(k)(v), s),
  iter: (f, m) => { for (const [k, v] of m.e) f(k)(v); },
  exists: (f, m) => m.e.some(([k, v]) => f(k)(v)),
  forall: (f, m) => m.e.every(([k, v]) => f(k)(v)),
  partition: (f, m) => [mk(m.e.filter(([k, v]) => f(k)(v))), mk(m.e.filter(([k, v]) => !f(k)(v)))],
};
const Set_ = {
  empty: mk([]),
  add: (x, s) => {
    const i = lowerBound(s.e, x, y => y);
    if (i < s.e.length && compare(s.e[i], x) === 0) return s;
    const e = s.e.slice(); e.splice(i, 0, x); return mk(e);
  },
  remove: (x, s) => {
    const i = lowerBound(s.e, x, y => y);
    if (i < s.e.length && compare(s.e[i], x) === 0) { const e = s.e.slice(); e.splice(i, 1); return mk(e); }
    return s;
  },
  contains: (x, s) => { const i = lowerBound(s.e, x, y => y); return i < s.e.length && compare(s.e[i], x) === 0; },
  count: s => s.e.length,
  isEmpty: s => s.e.length === 0,
  toList: s => fromA(s.e.slice()),
  ofList: xs => toA(xs).reduce((s, x) => Set_.add(x, s), Set_.empty),
  union: (a, b) => b.e.reduce((s, x) => Set_.add(x, s), a),
  intersect: (a, b) => mk(a.e.filter(x => Set_.contains(x, b))),
  difference: (a, b) => mk(a.e.filter(x => !Set_.contains(x, b))),
  map: (f, s) => Set_.ofList(fromA(s.e.map(x => f(x)))),
  filter: (f, s) => mk(s.e.filter(x => f(x))),
  fold: (f, st, s) => s.e.reduce((acc, x) => f(acc)(x), st),
  iter: (f, s) => { for (const x of s.e) f(x); },
  exists: (f, s) => s.e.some(x => f(x)),
  forall: (f, s) => s.e.every(x => f(x)),
};

// ---------------------------------------------------------------- JS interop (Fable.Core)
// Fable erases options at the JS boundary: Some x -> x, None -> undefined.
export const optErase = o => (o != null && o.$ === 1 ? o._0 : undefined);
/** `importSideEffects "./x.css"`: add the stylesheet once. */
export function importCss(url) {
  const doc = globalThis.document;
  if (!doc || [...doc.querySelectorAll("link[data-elc-css]")].some(l => l.getAttribute("data-elc-css") === url)) return;
  const link = doc.createElement("link");
  link.setAttribute("rel", "stylesheet");
  link.setAttribute("href", url);
  link.setAttribute("data-elc-css", url);
  doc.head.appendChild(link);
}
export const JsInterop = {
  /** `createObj [ "a" ==> 1 ]`: an F# list of (key, value) pairs -> a plain object. */
  createObj(kvs) { const o = {}; for (let l = kvs; l != null; l = l.t) o[l.h[0]] = l.h[1]; return o; },
};

export { Map_ as Map, Set_ as Set, List_ as List, Array_ as Array, Option_ as Option, Result_ as Result, String_ as String, Async_ as Async, Promise_ as Promise };
